//! A person's values: marked with whose they are as the state keeps them, cleared at the end of their day or by
//! `forget`, found by their person wherever they are, and sealed for a window that is not theirs.

use super::{Personal, Rec, Value};
use crate::map::Set;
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

/// The people whose forget is done, by the hex of their `Id`.
pub type Forgotten = Set<String>;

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
}
