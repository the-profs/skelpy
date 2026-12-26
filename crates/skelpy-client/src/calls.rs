//! The calls of effects a window made: those on their way, and why the last of each was refused, which a page reads by
//! the effect, `pending store` and `refusal store`, and by what the call was given first, `refusal store(shelf.id)`, so
//! that each row of a list says what became of its own button.

use skelpy_core::value::Value;
use skelpy_core::value::list::List;
use std::collections::HashSet;
use std::sync::Arc;

/// The most calls of which it is kept what was said.
const SAID: usize = 1000;

/// A call of an effect on its way: its id, the effect, its arguments, the input it was typed into with how many calls of
/// it came before, and what the client sent it from, which it is given back when the call is answered.
#[derive(Clone, Debug)]
pub struct Pending {
    /// The id of the call, which the server answers by, and runs it once by.
    pub id: String,
    /// The effect.
    pub name: String,
    /// Its arguments.
    pub args: Value,
    /// The input it was typed into, whose newer call overtakes it, or nothing.
    pub field: String,
    /// How many calls of inputs as they are typed came before it, so of two the later is known.
    pub generation: i64,
    /// What the client sent it from, as a form.
    pub from: Option<u32>,
}

/// The calls of a window.
#[derive(Debug, Default)]
pub struct Calls {
    /// Those on their way.
    pub(crate) pending: Vec<Pending>,
    /// The effects whose messages this person sent are not all delivered yet, as the server says.
    pub(crate) open: HashSet<String>,
    // What was said of the calls, the last at the end, each of an effect with what it was given: nothing when it was
    // made, and why when it was refused. One of the same call takes the place of the one before.
    said: Vec<(String, Value, Option<Value>)>,
}

// Whether a call was given these before anything else.
fn begins(args: &Value, first: &[Value]) -> bool {
    alike(args.items(), first) == first.len()
}

// How many of the first of these are the same.
fn alike<'a>(some: &'a List, others: impl IntoIterator<Item = &'a Value>) -> usize {
    some.iter().zip(others).take_while(|(one, other)| one == other).count()
}

impl Calls {
    /// Whether a call of an effect that was given these first is on its way, or, of any call of it, whether the server
    /// says that one is.
    #[must_use]
    pub fn pending(&self, name: &str, first: &[Value]) -> bool {
        self.pending.iter().any(|call| call.name == name && begins(&call.args, first))
            || first.is_empty() && self.open.contains(name)
    }

    /// Why the last call of an effect that was given these first was refused: an `Option` of it.
    #[must_use]
    pub fn refusal(&self, name: &str, first: &[Value]) -> Value {
        let last = self.said.iter().rev().find(|(of, args, _)| of == name && begins(args, first));
        last.and_then(|(_, _, why)| why.clone()).map_or(Value::None, |why| Value::Some(Arc::new(why)))
    }

    // A call is made, which clears why the one before it was refused.
    pub(crate) fn made(&mut self, name: &str, args: &Value) {
        self.say(name, args, None);
        // Nothing is kept of an effect with nothing to say.
        if !self.said.iter().any(|(of, _, why)| of == name && why.is_some()) {
            self.said.retain(|(of, ..)| of != name);
        }
    }

    // A call was refused, for a reason the page on the screen reads.
    pub(crate) fn refused(&mut self, name: &str, args: &Value, why: Value) {
        self.say(name, args, Some(why));
    }

    // What was said before of the same call goes, and so does a call that was made and that this one hides: whatever it
    // was given first that a call refused before it was given too, so was this one.
    fn say(&mut self, name: &str, args: &Value, why: Option<Value>) {
        self.said.retain(|(of, given, _)| of != name || given != args);
        let mut refused: Vec<Value> = Vec::new();
        self.said.retain(|(of, given, why)| {
            if of == name && why.is_some() {
                refused.push(given.clone());
            }
            let with = |other: &Value, before: &Value| alike(other.items(), before.items());
            of != name || why.is_some() || refused.iter().any(|before| with(given, before) > with(args, before))
        });
        if self.said.len() == SAID {
            self.said.remove(0);
        }
        self.said.push((name.to_string(), args.clone(), why));
    }
}

#[cfg(test)]
mod tests {
    use super::{Calls, Pending};
    use skelpy_core::value::Value;

    #[test]
    fn why_a_call_was_refused_is_known_by_what_it_was_given_first() {
        let given = |shelf: &str, boxes: i64| Value::List(vec![Value::text(shelf), Value::Int(boxes)].into());
        let said = |calls: &Calls, first: &[Value]| calls.refusal("store", first).show();
        let (tea, rice) = ([Value::text("tea")], [Value::text("rice")]);
        let mut calls = Calls::default();
        calls.made("store", &given("tea", 4));
        assert_eq!(calls.said.len(), 0, "nothing to say yet");
        calls.refused("store", &given("tea", 4), Value::text("full"));
        assert_eq!(
            (said(&calls, &[]), said(&calls, &tea), said(&calls, &rice)),
            ("some(full)".into(), "some(full)".into(), "none".into())
        );
        // A call of another shelf clears the last of all, and leaves what is said of this one.
        calls.made("store", &given("rice", 1));
        assert_eq!(
            (said(&calls, &[]), said(&calls, &tea), said(&calls, &rice)),
            ("none".into(), "some(full)".into(), "none".into())
        );
        calls.refused("store", &given("rice", 1), Value::text("gone"));
        assert_eq!(
            (said(&calls, &[]), said(&calls, &tea), said(&calls, &rice)),
            ("some(gone)".into(), "some(full)".into(), "some(gone)".into())
        );
        // Another call of the same shelf clears it, whatever else it is given, and what was said of the first is there for
        // who asks of it alone.
        calls.made("store", &given("tea", 1));
        assert_eq!(said(&calls, &tea), "none");
        assert_eq!(said(&calls, &[Value::text("tea"), Value::Int(4)]), "some(full)");
        calls.made("store", &given("tea", 4));
        calls.made("store", &given("rice", 1));
        assert_eq!(calls.said.len(), 0, "nothing to say any more");
    }

    // A window is open for days, and a call refused in it once may never be made again.
    #[test]
    fn what_is_kept_of_the_calls_made_does_not_grow_with_them() {
        let given = |shelf: i64, boxes: i64| Value::List(vec![Value::Int(shelf), Value::Int(boxes)].into());
        let mut calls = Calls::default();
        calls.refused("store", &given(1, 0), Value::text("full"));
        for n in 1..=5_000 {
            calls.made("store", &given(n % 2, n));
        }
        assert_eq!(calls.said.len(), 3, "the one refused, the last of its shelf, and the last of all");
        assert_eq!(calls.refusal("store", &[Value::Int(1)]), Value::None);
        assert_ne!(calls.refusal("store", &[Value::Int(1), Value::Int(0)]), Value::None);
        for n in 0..5_000 {
            calls.refused("store", &given(n, 1), Value::text("full"));
        }
        assert_eq!(calls.said.len(), super::SAID);
        assert_ne!(calls.refusal("store", &[Value::Int(4_999)]), Value::None);
    }

    #[test]
    fn a_call_on_its_way_is_known_by_what_it_was_given_first() {
        let mut calls = Calls::default();
        calls.pending.push(Pending {
            id: "1".into(),
            name: "store".into(),
            args: Value::List(vec![Value::text("tea"), Value::Int(4)].into()),
            field: String::new(),
            generation: 0,
            from: None,
        });
        calls.open.insert("send".into());
        assert!(calls.pending("store", &[]) && calls.pending("store", &[Value::text("tea")]));
        assert!(!calls.pending("store", &[Value::text("rice")]) && !calls.pending("sto", &[]));
        assert!(!calls.pending("store", &[Value::text("tea"), Value::Int(4), Value::Int(5)]));
        assert!(calls.pending("send", &[]) && !calls.pending("send", &[Value::text("tea")]));
    }
}
