//! A person's values: marked with whose they are as the state keeps them, cleared at the end of their day or by
//! `forget`, found by their person wherever they are, and sealed for a window that is not theirs.

use super::{Personal, Rec, Value};
use crate::map::{Map, Set};
use std::sync::Arc;

/// A day, in milliseconds: a value kept for a time is cleared at the end of a day.
pub const DAY: i64 = 86_400_000;

/// Whether a value of this subject is a person's: theirs, or of several people of whom they are one.
#[must_use]
pub fn is_of(subject: &Value, person: &Value) -> bool {
    match subject {
        Value::List(people) => people.iter().any(|one| one == person),
        one => one == person,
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

/// What the program says of a field of a record, as sealing a value asks it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The program has no record of that name.
    NoRecord,
    /// A field that is not a person's, or not a field of the record.
    Plain,
    /// A person's field: the field of the record that says whose it is, and, for a field kept for a time, how long,
    /// in milliseconds.
    Personal {
        /// The field that holds whose it is.
        subject: String,
        /// How long it is kept, or forever.
        keep: Option<i64>,
    },
}

/// A value as the state keeps it: each person's field of a record marked with its subject, and, of a field the
/// program keeps for a time, with the end of the day after which it is cleared, counted from `now`, when it is
/// written. A value that keeps its mark keeps its day: a row written again does not keep what it held longer.
/// `mark` says what the program says of a field of a record.
#[must_use]
pub fn seal_value(value: Value, mark: &impl Fn(&str, &str) -> Mark, now: Option<i64>) -> Value {
    sealed(&value, mark, now).unwrap_or(value)
}

/// A value sealed as `seal_value` seals it, or none when it is sealed already, as most rows written are.
#[must_use]
pub fn sealed(value: &Value, mark: &impl Fn(&str, &str) -> Mark, now: Option<i64>) -> Option<Value> {
    match value {
        Value::List(_)
        | Value::Some(_)
        | Value::Ok(_)
        | Value::Err(_)
        | Value::Personal(_)
        | Value::Tuple(_)
        | Value::Held(_)
        | Value::Map(_) => value.map_changed(&mut |child| sealed(child, mark, now)),
        Value::Rec(rec) => {
            let Some((name, _)) = rec.ty() else {
                return value.map_changed(&mut |child| sealed(child, mark, now));
            };
            if mark(name, "") == Mark::NoRecord {
                return None;
            }
            let mut out: Option<Vec<Value>> = None;
            for (at, (key, field)) in rec.iter().enumerate() {
                if let Some(next) = sealed_field(rec, name, key, field, mark, now) {
                    out.get_or_insert_with(|| rec.values().to_vec())[at] = next;
                }
            }
            out.map(|values| Value::Rec(rec.with_values(values.into_iter())))
        }
        _ => None,
    }
}

// A field of a record of `name` sealed, or none when it is sealed already.
fn sealed_field(
    fields: &Rec,
    name: &str,
    key: &str,
    field: &Value,
    mark: &impl Fn(&str, &str) -> Mark,
    now: Option<i64>,
) -> Option<Value> {
    if matches!(field.reveal(), Value::Forgotten) || matches!(field, Value::Forgotten) {
        return (!matches!(field, Value::Forgotten)).then_some(Value::Forgotten);
    }
    let revealed = field.reveal();
    let inner = sealed(revealed, mark, now);
    let Mark::Personal { subject, keep } = mark(name, key) else {
        // A field that is not a person's holds its value as it is.
        return match field {
            Value::Personal(_) => Some(inner.unwrap_or_else(|| revealed.clone())),
            _ => inner,
        };
    };
    let whose = fields.get(&subject).map_or(Value::None, |whose| whose.reveal().clone());
    let kept = if let Value::Personal(personal) = field { personal.until } else { None };
    let until = match (keep, now) {
        (Some(keep), Some(now)) => Some(kept.unwrap_or_else(|| day_after(now, keep))),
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
pub fn note_filed(value: &Value, mark: &impl Fn(&str, &str) -> Mark, now: i64, filed: &mut Filed) {
    match value {
        Value::Rec(rec) => {
            let ty = rec.ty();
            for (key, field) in rec.iter() {
                if let Some((name, _)) = ty
                    && let Mark::Personal { subject, keep } = mark(name, key)
                    && !matches!(field, Value::Personal(_) | Value::Forgotten)
                {
                    let whose = rec.get(&subject).map_or(&Value::None, |whose| whose.reveal());
                    filed.add(whose, keep.map(|keep| day_after(now, keep)));
                }
                note_filed(field.reveal(), mark, now, filed);
            }
        }
        Value::List(items) => items.iter().for_each(|item| note_filed(item, mark, now, filed)),
        Value::Tuple(items) => items.iter().for_each(|item| note_filed(item, mark, now, filed)),
        Value::Held(held) => held.values().iter().for_each(|item| note_filed(item, mark, now, filed)),
        Value::Map(map) => map.iter().for_each(|(_, item)| note_filed(item, mark, now, filed)),
        Value::Some(inner) | Value::Ok(inner) | Value::Err(inner) => note_filed(inner, mark, now, filed),
        Value::Personal(personal) => note_filed(&personal.value, mark, now, filed),
        _ => {}
    }
}

/// The end of the day a value written at `now` and kept for `keep` is cleared at.
#[must_use]
pub fn day_after(now: i64, keep: i64) -> i64 {
    (now + keep + DAY - 1).div_euclid(DAY) * DAY
}

/// The value with each person's value whose day has ended by `now` forgotten.
#[must_use]
pub fn clear_ended(value: Value, now: i64) -> Value {
    ended(&value, now).unwrap_or(value)
}

fn ended(value: &Value, now: i64) -> Option<Value> {
    match value {
        Value::Personal(personal) if personal.until.is_some_and(|day| day <= now) => Some(Value::Forgotten),
        other => other.map_changed(&mut |child| ended(child, now)),
    }
}

/// The value with each of a person's values forgotten.
#[must_use]
pub fn redact(value: Value, person: &Value) -> Value {
    redacted(&value, person).unwrap_or(value)
}

fn redacted(value: &Value, person: &Value) -> Option<Value> {
    match value {
        Value::Personal(personal) if is_of(&personal.subject, person) => Some(Value::Forgotten),
        other => other.map_changed(&mut |child| redacted(child, person)),
    }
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

/// Where each person's values are: by the hex of their `Id`, the places, each a domain and the `Id`s of the rows down
/// to it, `orders:0123...`.
pub type Marks = Map<String, Set<String>>;

/// The people whose forget is done, by the hex of their `Id`.
pub type Forgotten = Set<String>;

// Each mark of a value, with the place it is at: a row of a list that has an `id` is a place under the place of its
// list. A place is written out only when a mark is found in it, since most rows hold none.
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

/// Adds the marks of a value at a domain to the index; a person found again is no longer one whose forget is done.
pub fn index_marks(index: &mut Marks, forgotten: &mut Forgotten, value: &Value, domain: &str) {
    walk_marks(value, &mut Vec::new(), domain, &mut |person, place| {
        forgotten.remove(&person);
        index.entry(person).or_default().insert(place);
    });
}

/// Takes the marks of a value at a domain out of the index, as `index_marks` put them in.
pub fn unindex_marks(index: &mut Marks, value: &Value, domain: &str) {
    walk_marks(value, &mut Vec::new(), domain, &mut |person, place| {
        if let Some(places) = index.get_mut(&person) {
            places.remove(&place);
            if places.is_empty() {
                index.remove(&person);
            }
        }
    });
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

    fn marks(record: &str, field: &str) -> Mark {
        match (record, field) {
            ("Note", "text") => Mark::Personal { subject: "author".into(), keep: Some(DAY) },
            ("Note", _) => Mark::Plain,
            _ => Mark::NoRecord,
        }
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
        assert_eq!(clear_ended(sealed.clone(), 5 * DAY).items()[0].field("text"), Some(&Value::Forgotten));
        assert_eq!(subjects(&sealed), vec![Value::Id(ANNA)]);
        assert_eq!(redact(sealed.clone(), &Value::Id(BRUNO)), sealed);
        assert_eq!(redact(sealed, &Value::Id(ANNA)).items()[0].field("text"), Some(&Value::Forgotten));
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
    fn the_marks_are_indexed_by_person_and_row() {
        let sealed = seal_value(Value::List(vec![note(ANNA, Value::text("hi"))].into()), &marks, None);
        let (mut index, mut forgotten) = (Marks::default(), Forgotten::from_iter([Value::Id(ANNA).key()]));
        index_marks(&mut index, &mut forgotten, &sealed, "notes");
        let place = format!("notes:{}", Value::Id([9; 16]).key());
        assert_eq!(index[&Value::Id(ANNA).key()], Set::from_iter([place]));
        assert!(forgotten.is_empty());
        unindex_marks(&mut index, &sealed, "notes");
        assert!(index.is_empty());
    }
}
