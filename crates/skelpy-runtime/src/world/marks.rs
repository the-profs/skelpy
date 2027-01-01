//! Where each person's values are (docs/design/personal.md): by person, the places, so a `forget` clears them where
//! they are and reads nothing else; and those in the log once more, in the order of its events, so what a checkpoint
//! keeps of them, and what is let go of with the events the archive takes, costs the places that changed and not
//! every place there is (docs/design/disk.md). A forget takes no place out of that list: it says the event up to
//! which the person's places are nobody's, and the list is read without them.

use skelpy_core::log::event::Event;
use skelpy_core::map::{Map, Set};
use skelpy_core::ordered::Ordered;
use skelpy_core::value::Value;
use skelpy_core::value::personal::{Forgotten, each_mark};
use skelpy_core::value::tree::Tree;
use std::sync::Arc;

// A place in the log: its event, whose value is there, and the rows down to it under the event, `:<id>` for each.
type InLog = (i64, Arc<str>, Arc<str>);

/// The event a place of a person's value in the log is in, as a checkpoint says it, `log:<seq>` and the rows under it,
/// with those rows; none for a place that is not in the log.
pub(crate) fn in_log(place: &str) -> Option<(i64, &str)> {
    let rest = place.strip_prefix("log:")?;
    let end = rest.find(':').unwrap_or(rest.len());
    Some((rest[..end].parse().ok()?, &rest[end..]))
}

/// Where each person's values are: in the state, in the messages that wait, and in the events.
#[derive(Clone, Default)]
pub(crate) struct Marks {
    // By the hex of a person's `Id`, the places, of which a person here has one at least.
    by_person: Map<Arc<str>, Places>,
    // Those in the log, each once more.
    log: LogMarks,
    // Those the archive took that a person's own may still hold, while they are let go of; none once they all are.
    going: Option<Going>,
    // How many places the events added since some of those were last gone through.
    added: usize,
}

// The places in the events up to one, which the archive took: the log's own list holds them no more, nobody is at
// one any more, and each person's own lets go of theirs as the list of them is gone through, some at the end of each
// turn of a server, so no turn looks at more of them than a thousand and what it added itself. Many people at many
// places are let go of so; a few are, at once.
#[derive(Clone)]
struct Going {
    // The last of those events.
    up_to: i64,
    // The places, in the order of their events, and how many of them were gone through. Those the archive takes
    // before these are all gone through follow them here.
    places: Tree<InLog, ()>,
    done: usize,
    // What was let go of so far, freed with the places once they are all gone through.
    freed: Freed,
}

// The people of whom nothing was left.
#[derive(Clone, Default)]
struct Freed {
    people: Vec<(Arc<str>, Places)>,
}

#[derive(Clone, Default)]
struct Places {
    // In the state, `name:<shared>`, and in the messages that wait, `msg:<key>`, each with the `Id`s of the rows down
    // to the value, `:<id>` for each.
    held: Set<String>,
    // The events that hold a value of theirs, in their order, each once. Most people are in a few, and an event is
    // added after those before it. Where in an event the value is, the log's own list says.
    events: Vec<i64>,
}

impl Places {
    fn none(&self) -> bool {
        self.held.is_empty() && self.events.is_empty()
    }

    // Whether the person is anywhere, the events up to one being the archive's: the last place in the log says it
    // for all of them.
    fn any_after(&self, taken: i64) -> bool {
        !self.held.is_empty() || self.events.last().is_some_and(|event| *event > taken)
    }

    // The events up to one let go of; whether nothing is left of the person, who is then let go of whole.
    fn cut(&mut self, up_to: i64) -> bool {
        let before = self.events.partition_point(|event| *event <= up_to);
        if before == self.events.len() && self.held.is_empty() {
            return true;
        }
        self.events.drain(..before);
        false
    }
}

/// Where people's values are in the log, in the order of its events: holding it as it is costs a count, whatever is
/// added to it after, so a checkpoint is given it as it was when the checkpoint was taken.
#[derive(Clone, Default)]
pub(crate) struct LogMarks {
    places: Tree<InLog, ()>,
    // The people a forget cleared, each with the event of it: a place of theirs in an event up to that one is
    // nobody's, and is read as if it were not there. It leaves the list with the events the archive takes.
    gone: Arc<Map<Arc<str>, i64>>,
}

/// The places let go of with the events the archive took. Freeing them takes as long as they are many, so whoever let
/// go of them frees them where nothing waits for it.
pub(crate) struct LetGo {
    _freed: Freed,
    _log: Tree<InLog, ()>,
}

impl Going {
    fn let_go(self) -> LetGo {
        LetGo { _freed: self.freed, _log: self.places }
    }
}

/// The most people a server looks at, each one, when the archive takes events; and how many of the places the archive
/// took are gone through at the end of a turn otherwise, beside as many as the turn added (`Marks::let_go_of_some`).
/// A thousand of either take a quarter of a millisecond.
pub(crate) const AT_A_TIME: usize = 1024;

impl LogMarks {
    // How many places are in the events up to one.
    fn up_to(&self, seq: i64) -> usize {
        let next: InLog = (seq.saturating_add(1), Arc::from(""), Arc::from(""));
        self.places.rank(&next)
    }

    // Whether a place is somebody's: its person was not cleared by a forget at its event or after.
    fn holds(&self, seq: i64, person: &str) -> bool {
        self.gone.get(person).is_none_or(|cleared| seq > *cleared)
    }

    /// What a checkpoint says of them: of each person, in the order of their hex, the places in the events after one,
    /// in their order as texts. It reads each of those places, so whoever writes the checkpoint works it out.
    pub(crate) fn after(&self, seq: i64) -> Ordered<Vec<String>> {
        let mut by_person: Map<&str, Vec<String>> = Map::default();
        let after = self.places.iter_from(self.up_to(seq));
        for ((seq, person, rows), ()) in after.filter(|((seq, person, _), ())| self.holds(*seq, person)) {
            by_person.entry(&**person).or_default().push(format!("log:{seq}{rows}"));
        }
        let mut people: Vec<(&str, Vec<String>)> = by_person.into_iter().collect();
        people.sort_unstable_by_key(|(person, _)| *person);
        let mut marks = Ordered::default();
        for (person, mut places) in people {
            places.sort_unstable();
            marks.insert(person, places);
        }
        marks
    }
}

impl Marks {
    // The last event whose places the archive took and a person's own may still hold.
    fn taken(&self) -> i64 {
        self.going.as_ref().map_or(i64::MIN, |going| going.up_to)
    }

    /// Whether anything of a person is anywhere.
    pub(crate) fn holds(&self, person: &str) -> bool {
        self.by_person.get(person).is_some_and(|places| places.any_after(self.taken()))
    }

    /// The places of a person's values in the state and in the messages that wait.
    pub(crate) fn held(&self, person: &str) -> impl Iterator<Item = &str> {
        self.by_person.get(person).into_iter().flat_map(|places| &places.held).map(String::as_str)
    }

    /// The events that hold a person's values, from the first on, each once.
    pub(crate) fn events(&self, person: &str) -> impl Iterator<Item = i64> {
        let taken = self.taken();
        let events = self.by_person.get(person).into_iter().flat_map(|places| &places.events);
        events.copied().filter(move |seq| *seq > taken)
    }

    /// Where people's values are in the log, as it is now.
    pub(crate) fn log(&self) -> LogMarks {
        self.log.clone()
    }

    /// The marks of a value of the state, or of a message that waits, added at its domain; a person found again is no
    /// longer one whose forget is done.
    pub(crate) fn add(&mut self, forgotten: &mut Forgotten, value: &Value, domain: &str) {
        debug_assert!(in_log(domain).is_none(), "an event is added whole");
        each_mark(value, domain, &mut |person, place| {
            forgotten.found(&person);
            self.by_person.entry(Arc::from(person)).or_default().held.insert(place);
        });
    }

    /// The marks of a value of the state, or of a message that waited, taken out of its domain, as `add` put them in.
    pub(crate) fn take(&mut self, value: &Value, domain: &str) {
        debug_assert!(in_log(domain).is_none(), "the events are let go of from the first on, or with their person");
        each_mark(value, domain, &mut |person, place| {
            if let Some(places) = self.by_person.get_mut(person.as_str()) {
                places.held.remove(&place);
                if places.none() {
                    self.by_person.remove(person.as_str());
                }
            }
        });
    }

    /// The marks of an event added; a person found again is no longer one whose forget is done.
    pub(crate) fn add_event(&mut self, forgotten: &mut Forgotten, event: &Event) {
        // An event the archive took that comes again, which no log gives, is a place like another: nothing of the
        // archive's is left for a person's own to hold beside it.
        if event.seq <= self.taken() {
            drop(self.let_go_some(usize::MAX));
        }
        // A place in an event is kept as the event's number and the rows down to it, so it is asked under no domain.
        for value in [&event.writes, &event.args, &event.schedule, &event.result, &event.declassify, &event.answers] {
            each_mark(value, "", &mut |person, place| {
                forgotten.found(&person);
                let places = self.by_person.entry(Arc::from(person));
                // The person's hex is kept once, whatever number of places it is at.
                let person = places.key().clone();
                let events = &mut places.or_default().events;
                if let Err(after) = events.binary_search(&event.seq) {
                    events.insert(after, event.seq);
                }
                // A person found in an event a forget cleared them up to, as no log gives one: the places the list
                // still holds of them up to it are taken out, which it is gone through for, and they are at this one.
                if let Some(cleared) = self.log.gone.get(&person).copied().filter(|cleared| event.seq <= *cleared) {
                    let up_to = self.log.places.iter().take_while(|((seq, _, _), ())| *seq <= cleared);
                    let theirs: Vec<InLog> =
                        up_to.filter(|((_, who, _), ())| **who == *person).map(|(place, ())| place.clone()).collect();
                    self.log.places.take_each(&theirs);
                    Arc::make_mut(&mut self.log.gone).remove(&person);
                }
                // An event is looked through once more when its commit forgets someone: a place is kept once.
                let held = self.log.places.len();
                self.log.places.put((event.seq, person, Arc::from(place)), ());
                self.added += self.log.places.len() - held;
            });
        }
    }

    /// Every place in the state let go of, before the whole of the state is looked through again.
    pub(crate) fn clear_state(&mut self) {
        self.by_person.retain(|_, places| {
            places.held.retain(|place| !place.starts_with("name:"));
            !places.none()
        });
    }

    /// Every place of a person let go of, as the forget of an event clears what is there: those they were at in the
    /// state and in the messages that wait are given, for what is there to be cleared. Theirs in the log stay in its
    /// list, which is not gone through: they are in events up to this one, and the list says those are nobody's from
    /// here on, however many they are.
    pub(crate) fn forget(&mut self, person: &str, event: i64) -> Set<String> {
        let taken = self.taken();
        let Some((person, places)) = self.by_person.remove_entry(person) else { return Set::default() };
        // The log's own list holds none of the places the archive took.
        if places.events.last().is_some_and(|last| *last > taken) {
            Arc::make_mut(&mut self.log.gone).insert(person, event);
        }
        places.held
    }

    /// The places in the events up to one let go of, as the archive takes the events: from here on the log's own list
    /// holds none of them and nobody is at one. `whole` says each person's own lets go of theirs here too, as a
    /// command does it when its commit returns: the people are looked through when they are fewer than those places,
    /// and the places are gone through otherwise, so it costs the fewer of the two, and never every place there is.
    /// Without it, as on a server, a thousand people or fewer are looked through here, and with more the places are
    /// gone through at the ends of the turns after (`let_go_of_some`), each person's own holding theirs until then;
    /// what an earlier time left to go through is not hurried, and these follow it. What is to be freed, when
    /// everything is let go of here: it takes as long to free as it is much.
    pub(crate) fn drop_log_up_to(&mut self, seq: i64, whole: bool) -> Option<LetGo> {
        let gone = self.log.up_to(seq);
        if gone > 0 {
            let places = self.log.places.slice(0, gone);
            self.log.places = self.log.places.slice(gone, self.log.places.len());
            // The people a forget cleared up to an event the archive took are at no place the list still holds.
            if self.log.gone.values().any(|cleared| *cleared <= seq) {
                Arc::make_mut(&mut self.log.gone).retain(|_, cleared| *cleared > seq);
            }
            match &mut self.going {
                // The log's list held nothing at or before the events taken earlier, so these come after those.
                Some(going) => {
                    going.places = going.places.join(&places);
                    going.up_to = going.up_to.max(seq);
                }
                None => self.going = Some(Going { up_to: seq, places, done: 0, freed: Freed::default() }),
            }
        }
        let Going { up_to, places, done, freed } = self.going.as_mut()?;
        let people = self.by_person.len();
        if people <= places.len() - *done && (whole || people <= AT_A_TIME) {
            let left: Vec<_> = self.by_person.extract_if(|_, places| places.cut(*up_to)).collect();
            freed.people.extend(left);
            return self.going.take().map(Going::let_go);
        }
        if whole { self.let_go_some(usize::MAX) } else { None }
    }

    /// Whether places the archive took are still to be gone through.
    pub(crate) fn going_through(&self) -> bool {
        self.going.is_some()
    }

    /// Some of the places the archive took gone through, as at the end of a turn: a thousand, and as many as the
    /// events added since the last time, so those left never grow, whatever a turn adds, and a turn goes through no
    /// more than its own work and a thousand. What is to be freed, once they all are.
    pub(crate) fn let_go_of_some(&mut self) -> Option<LetGo> {
        let added = std::mem::take(&mut self.added);
        self.let_go_some(AT_A_TIME + added)
    }

    // As many as `most` of the places the archive took gone through, each let go of by the person at it. What is to be
    // freed, once they all are.
    fn let_go_some(&mut self, most: usize) -> Option<LetGo> {
        let Marks { by_person, going, .. } = self;
        let Going { up_to, places, done, freed } = going.as_mut()?;
        let mut left: Vec<&Arc<str>> = Vec::new();
        let before = *done;
        for ((_, person, _), ()) in places.iter_from(before).take(most) {
            *done += 1;
            // A person at several of them lets go of all at the first, and is one of whom nothing is left once.
            if by_person.get_mut(person).is_some_and(|places| places.cut(*up_to)) {
                left.push(person);
            }
        }
        freed.people.extend(left.into_iter().filter_map(|person| by_person.remove_entry(person)));
        if *done < places.len() {
            return None;
        }
        going.take().map(Going::let_go)
    }

    /// The places a checkpoint says, of the events before it, taken as where people's values are in the log, each a
    /// person and a place. Each person's own are made of them by `keep_log_up_to`, which what opens a log calls once
    /// it holds the events after the checkpoint.
    pub(crate) fn read_log<'a>(&mut self, places: impl Iterator<Item = (&'a str, &'a str)>) {
        let mut people: Map<&str, Arc<str>> = Map::default();
        let mut held: Vec<InLog> = places
            .filter_map(|(person, place)| {
                let (seq, rows) = in_log(place)?;
                Some((seq, people.entry(person).or_insert_with(|| Arc::from(person)).clone(), Arc::from(rows)))
            })
            .collect();
        held.sort_unstable();
        held.dedup();
        self.log =
            LogMarks { places: Tree::from_sorted(held.into_iter().map(|place| (place, ()))), gone: Arc::default() };
    }

    /// Everything let go of but the places in the events up to one, which are on the store and not in memory to be
    /// looked through again: with none, everything. A person of those places is not one whose forget is done.
    pub(crate) fn keep_log_up_to(&mut self, seq: Option<i64>, forgotten: &mut Forgotten) {
        // Each person's own is made again from the log's list, which holds nothing the archive took.
        self.going = None;
        self.by_person.clear();
        let kept = seq.map_or(0, |seq| self.log.up_to(seq));
        self.log.places = self.log.places.slice(0, kept);
        for ((seq, person, _), ()) in
            self.log.places.iter().filter(|((seq, person, _), ())| self.log.holds(*seq, person))
        {
            forgotten.found(person);
            let events = &mut self.by_person.entry(person.clone()).or_default().events;
            if events.last() != Some(seq) {
                events.push(*seq);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skelpy_core::value::Personal;

    const ANNA: [u8; 16] = [1; 16];
    const BRUNO: [u8; 16] = [2; 16];

    fn of(who: [u8; 16], value: Value) -> Value {
        Value::Personal(Arc::new(Personal { subject: Value::Id(who), value, until: None, readers: Vec::new() }))
    }

    fn row(id: u8, who: [u8; 16]) -> Value {
        skelpy_core::log::event::record(vec![("id", Value::Id([id; 16])), ("note", of(who, Value::text("a note")))])
    }

    fn event(seq: i64, args: Value) -> Event {
        Event {
            seq,
            time: 0,
            caller: Value::None,
            name: "note".to_string(),
            args,
            result: Value::None,
            reads: Value::None,
            writes: Value::None,
            schema: Arc::default(),
            schedule: Value::None,
            gate_key: String::new(),
            declassify: Value::None,
            next: -1,
            call: String::new(),
            answers: Value::None,
        }
    }

    fn key(who: [u8; 16]) -> String {
        Value::Id(who).key()
    }

    // Of a person, the places in the state and in the messages in order, and the events.
    fn places(marks: &Marks, who: [u8; 16]) -> (Vec<String>, Vec<i64>) {
        let mut held: Vec<String> = marks.held(&key(who)).map(str::to_string).collect();
        held.sort_unstable();
        (held, marks.events(&key(who)).collect())
    }

    // What a checkpoint says of the log: of each person it says any of, the places.
    type Said = Vec<(String, Vec<String>)>;

    // What a checkpoint says of the log after an event.
    fn said(log: &LogMarks, after: i64) -> Said {
        log.after(after).iter().map(|(person, places)| (person.to_string(), places.clone())).collect()
    }

    #[test]
    fn the_places_in_the_log_are_kept_by_person_and_by_event_alike() {
        let (mut marks, mut forgotten) = (Marks::default(), Forgotten::default());
        forgotten.said(&key(ANNA), 2, false);
        marks.add(&mut forgotten, &Value::List(vec![row(7, ANNA), row(8, BRUNO)].into()), "name:notes");
        assert!(!forgotten.contains(&key(ANNA)), "a person found again is no longer forgotten");
        assert_eq!(forgotten.last(&key(ANNA)), Some(2), "and the event of their forget is kept");
        marks.add_event(&mut forgotten, &event(3, of(BRUNO, Value::Int(1))));
        marks.add_event(&mut forgotten, &event(4, Value::List(vec![row(7, ANNA), row(9, ANNA)].into())));
        marks.add_event(&mut forgotten, &event(12, of(ANNA, of(BRUNO, Value::Int(2)))));
        marks.add_event(&mut forgotten, &event(12, of(ANNA, Value::Int(3))));
        let id = |n: u8| Value::Id([n; 16]).key();
        let in_notes = |n: u8| vec![format!("name:notes:{}", id(n))];
        // An event that holds two values of a person is one event of theirs.
        assert_eq!(places(&marks, ANNA), (in_notes(7), vec![4, 12]));
        assert_eq!(places(&marks, BRUNO), (in_notes(8), vec![3, 12]));
        // A checkpoint says the people in the order of their hex, and of each the places in their order as texts.
        let annas = vec!["log:12".to_string(), format!("log:4:{}", id(7)), format!("log:4:{}", id(9))];
        let brunos = vec!["log:12".to_string(), "log:3".to_string()];
        assert_eq!(said(&marks.log(), 0), [(key(ANNA), annas), (key(BRUNO), brunos.clone())]);
        // Of the events after one, it says those and no other.
        let twelfth = vec!["log:12".to_string()];
        assert_eq!(said(&marks.log(), 4), [(key(ANNA), twelfth.clone()), (key(BRUNO), twelfth.clone())]);
        assert!(marks.log().after(12).is_empty());

        // What was held of the log before is as it was, whatever is added after.
        let before = marks.log();
        marks.add_event(&mut forgotten, &event(13, of(BRUNO, Value::Int(4))));
        assert_eq!(before.after(0).get(&key(BRUNO)), Some(&brunos));
        assert_eq!(said(&marks.log(), 12), [(key(BRUNO), vec!["log:13".to_string()])]);

        // The events the archive takes are let go of, those and no other, and a person with nothing else is held no more.
        marks.take(&Value::List(vec![row(8, BRUNO)].into()), "name:notes");
        drop(marks.drop_log_up_to(4, true));
        assert_eq!(places(&marks, ANNA), (in_notes(7), vec![12]));
        assert_eq!(places(&marks, BRUNO), (vec![], vec![12, 13]));
        assert_eq!(said(&marks.log(), 0).len(), 2);
        assert!(
            marks.drop_log_up_to(4, true).is_none(),
            "let go of twice, nothing more goes, and nothing is to be freed"
        );
        assert_eq!(places(&marks, BRUNO).1, [12, 13]);
        assert_eq!(said(&before, 4), [(key(ANNA), twelfth.clone()), (key(BRUNO), twelfth.clone())]);

        // A forget lets go of every place of its person, in the log too, and of no one else's.
        marks.forget(&key(BRUNO), 13);
        assert!(!marks.holds(&key(BRUNO)) && marks.holds(&key(ANNA)));
        assert_eq!(places(&marks, BRUNO), (vec![], vec![]));
        assert_eq!(said(&marks.log(), 0), [(key(ANNA), twelfth)]);
        marks.forget(&key(BRUNO), 13);
        marks.clear_state();
        assert_eq!(places(&marks, ANNA), (vec![], vec![12]));
        drop(marks.drop_log_up_to(i64::MAX, true));
        assert!(!marks.holds(&key(ANNA)) && marks.log().after(0).is_empty());
    }

    // A forget takes no place out of the log's list, however many its person is at: the list is read without them
    // from there on, what was held of it before says them still, and they leave it with the events the archive takes.
    // A person found again is at the places after their forget, and at no other.
    #[test]
    fn a_forget_leaves_the_list_of_the_log_as_it_is_and_it_is_read_without_the_person() {
        let (mut marks, mut forgotten) = (Marks::default(), Forgotten::default());
        let id = |n: u8| Value::Id([n; 16]).key();
        let both = |n: i64| Value::List(vec![of(BRUNO, Value::Int(n)), of(ANNA, Value::Int(n))].into());
        marks.add_event(&mut forgotten, &event(1, of(ANNA, Value::Int(1))));
        marks.add_event(&mut forgotten, &event(2, Value::List(vec![row(7, ANNA), row(8, BRUNO), row(9, ANNA)].into())));
        // The event of the forget holds them too, as the commit that forgets someone is looked through before it does.
        marks.add_event(&mut forgotten, &event(3, both(3)));
        let brunos = vec![format!("log:2:{}", id(8)), "log:3".to_string()];
        let (before, held) = (marks.log(), marks.log.places.len());
        assert_eq!(held, 6);
        assert!(marks.forget(&key(ANNA), 3).is_empty(), "nothing of theirs was in the state");
        forgotten.said(&key(ANNA), 3, false);
        assert_eq!(marks.log.places.len(), held, "no place is taken out");
        assert_eq!((places(&marks, ANNA), marks.holds(&key(ANNA))), ((vec![], vec![]), false));
        assert_eq!(said(&marks.log(), 0), [(key(BRUNO), brunos.clone())]);
        assert_eq!(said(&marks.log(), 2), [(key(BRUNO), vec!["log:3".to_string()])]);
        assert_eq!(said(&before, 0).len(), 2, "what a checkpoint was given before the forget is as it was");

        // Found again after it, they are at that place alone, and forgotten again, at none.
        marks.add_event(&mut forgotten, &event(4, of(ANNA, Value::Int(4))));
        assert!(!forgotten.contains(&key(ANNA)));
        assert_eq!(places(&marks, ANNA).1, [4]);
        assert_eq!(said(&marks.log(), 0), [(key(ANNA), vec!["log:4".to_string()]), (key(BRUNO), brunos.clone())]);
        marks.forget(&key(ANNA), 5);
        forgotten.said(&key(ANNA), 5, false);
        assert_eq!(said(&marks.log(), 0), [(key(BRUNO), brunos.clone())]);

        // What opens a log again keeps the places up to an event: none of them is theirs, and they are not found by one.
        let mut opened = marks.clone();
        opened.keep_log_up_to(Some(2), &mut forgotten);
        assert!(forgotten.contains(&key(ANNA)));
        assert_eq!((places(&opened, ANNA).1, places(&opened, BRUNO).1), (vec![], vec![2]));
        assert_eq!(said(&opened.log(), 0), [(key(BRUNO), brunos[..1].to_vec())]);

        // An event up to that of a forget that holds them, which no log gives: they are at it, and at none of the
        // places the forget cleared, which are taken out of the list for it.
        let mut given = marks.clone();
        given.add_event(&mut forgotten, &event(2, of(ANNA, Value::Int(2))));
        assert_eq!((places(&given, ANNA).1, given.log.places.len(), given.log.gone.len()), (vec![2], 3, 0));
        assert_eq!(said(&given.log(), 0), [(key(ANNA), vec!["log:2".to_string()]), (key(BRUNO), brunos.clone())]);

        // The archive takes the events: their places leave the list with them, and what said they were nobody's does
        // once the event of the forget is taken.
        drop(marks.drop_log_up_to(3, true));
        assert_eq!((marks.log.places.len(), marks.log.gone.len()), (1, 1));
        assert!(marks.log().after(0).is_empty() && !marks.holds(&key(BRUNO)));
        drop(marks.drop_log_up_to(5, true));
        assert_eq!((marks.log.places.len(), marks.log.gone.len()), (0, 0));
        // A person all of whose events the archive took is at no place the list holds, and nothing is said of them.
        marks.add_event(&mut forgotten, &event(6, of(BRUNO, Value::Int(6))));
        marks.add(&mut forgotten, &of(BRUNO, Value::Int(7)), "name:kept");
        for n in 0..=u8::try_from(AT_A_TIME / 256).unwrap() {
            let people = (0..=255u8).map(|m| of([n + 3, m, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], Value::Int(1)));
            marks.add_event(&mut forgotten, &event(7, Value::List(people.collect::<Vec<_>>().into())));
        }
        assert!(marks.drop_log_up_to(6, false).is_none() && marks.going_through(), "more people than are looked at");
        assert_eq!(marks.forget(&key(BRUNO), 8).len(), 1);
        assert_eq!(marks.log.gone.len(), 0);
    }

    #[test]
    fn the_places_a_checkpoint_says_are_those_kept_when_the_rest_is_looked_through_again() {
        let (mut marks, mut forgotten) = (Marks::default(), Forgotten::default());
        marks.add(&mut forgotten, &row(7, ANNA), "msg:m1");
        marks.add_event(&mut forgotten, &event(2, of(ANNA, Value::Int(1))));
        marks.add_event(&mut forgotten, &event(5, Value::List(vec![row(7, BRUNO)].into())));
        marks.add_event(&mut forgotten, &event(9, of(ANNA, Value::Int(1))));
        assert_eq!(places(&marks, ANNA), (vec!["msg:m1".to_string()], vec![2, 9]));
        let whole = marks.log().after(0);
        // Read from what a checkpoint says, in whatever order it says it and with a place said twice, the log's places
        // are the same; one that is not in the log is none of them.
        let mut read = Marks::default();
        let mut told: Vec<(&str, &str)> = whole
            .iter()
            .flat_map(|(person, places)| places.iter().map(move |place| (person, place.as_str())))
            .collect();
        told.reverse();
        told.push(told[0]);
        told.push((told[0].0, "name:notes"));
        read.read_log(told.into_iter());
        assert_eq!(said(&read.log(), 0), said(&marks.log(), 0));
        forgotten.said(&key(BRUNO), 2, false);
        read.keep_log_up_to(Some(5), &mut forgotten);
        assert!(!forgotten.contains(&key(BRUNO)), "a person the events before a checkpoint hold is not forgotten");
        assert_eq!((places(&read, ANNA), places(&read, BRUNO)), ((vec![], vec![2]), (vec![], vec![5])));
        let fifth = vec![format!("log:5:{}", Value::Id([7; 16]).key())];
        assert_eq!(said(&read.log(), 0), [(key(ANNA), vec!["log:2".to_string()]), (key(BRUNO), fifth)]);
        // The events read after the checkpoint are added to those, and let go of with them.
        read.add_event(&mut forgotten, &event(9, of(ANNA, Value::Int(1))));
        drop(read.drop_log_up_to(2, true));
        assert_eq!((places(&read, ANNA).1, places(&read, BRUNO).1), (vec![9], vec![5]));
        // Found by the places when they are fewer than the people, a person with nothing else is held no more either.
        drop(read.drop_log_up_to(5, true));
        assert!(!read.holds(&key(BRUNO)) && places(&read, ANNA).1 == [9]);
        assert_eq!(said(&read.log(), 0), [(key(ANNA), vec!["log:9".to_string()])]);
        // With no checkpoint to stand on, nothing is kept.
        marks.keep_log_up_to(None, &mut forgotten);
        assert!(!marks.holds(&key(ANNA)) && marks.log().after(0).is_empty());
    }

    #[test]
    fn many_places_of_a_person_are_let_go_of_as_a_few_are() {
        let (mut marks, mut forgotten) = (Marks::default(), Forgotten::default());
        for seq in 1..=80 {
            marks.add_event(&mut forgotten, &event(seq, of(ANNA, Value::Int(seq))));
        }
        marks.add_event(&mut forgotten, &event(81, of(BRUNO, Value::Int(0))));
        let events = |marks: &Marks| places(marks, ANNA).1;
        let counted = |marks: &Marks| said(&marks.log(), 0).iter().map(|(_, places)| places.len()).collect::<Vec<_>>();
        // More than are freed where they are, then a few, then none: each time those up to the event, and no other.
        drop(marks.drop_log_up_to(70, true));
        assert_eq!((events(&marks), counted(&marks)), ((71..=80).collect(), vec![10, 1]));
        drop(marks.drop_log_up_to(75, true));
        assert_eq!((events(&marks), counted(&marks)), ((76..=80).collect(), vec![5, 1]));
        drop(marks.drop_log_up_to(75, true));
        assert_eq!((events(&marks), counted(&marks)), ((76..=80).collect(), vec![5, 1]));
        // The person all of whose places go is held no more, and the other is as they were.
        drop(marks.drop_log_up_to(80, true));
        assert!(!marks.holds(&key(ANNA)) && places(&marks, BRUNO).1 == [81]);
        assert_eq!(counted(&marks), [1]);
        // An event added after is added to what is left.
        marks.add_event(&mut forgotten, &event(82, of(ANNA, Value::Int(1))));
        assert_eq!((events(&marks), counted(&marks)), (vec![82], vec![1, 1]));
    }

    // A person forgotten is at no place of the log, and everybody else is where they were: whether the person was at a
    // good part of its places, which are then listed again without theirs, or at a few, which are taken out one at
    // a time; and with places the archive took, which the log's list holds no more.
    #[test]
    fn a_person_forgotten_is_at_no_place_of_the_log_whether_they_were_at_many_or_at_a_few() {
        for (theirs, others, taken) in [(80, 3, 0), (2, 400, 0), (1, 0, 0), (80, 80, 30), (2, 400, 300)] {
            let (mut marks, mut forgotten) = (Marks::default(), Forgotten::default());
            let mut expected: Vec<String> = Vec::new();
            for seq in 1..=i64::from(theirs.max(others)) {
                // An event of each, and one of both, whose place of the other stays.
                let both = Value::List(vec![of(ANNA, Value::Int(seq)), of(BRUNO, Value::Int(seq))].into());
                let args = match (seq <= i64::from(theirs), seq <= i64::from(others)) {
                    (true, true) => both,
                    (true, false) => of(ANNA, Value::Int(seq)),
                    _ => of(BRUNO, Value::Int(seq)),
                };
                marks.add_event(&mut forgotten, &event(seq, args));
            }
            drop(marks.drop_log_up_to(taken, true));
            let before = said(&marks.log(), 0);
            if let Some((_, places)) = before.iter().find(|(person, _)| *person == key(BRUNO)) {
                expected.clone_from(places);
            }
            marks.forget(&key(ANNA), 999);
            let left: Said = if expected.is_empty() { Vec::new() } else { vec![(key(BRUNO), expected.clone())] };
            assert_eq!(said(&marks.log(), 0), left, "{theirs} places of the person among {others}, {taken} taken");
            assert!(!marks.holds(&key(ANNA)) && places(&marks, ANNA).1.is_empty());
            assert_eq!(places(&marks, BRUNO).1.len(), expected.len());
            // An event of theirs added after is the only place they are at.
            marks.add_event(&mut forgotten, &event(1000, of(ANNA, Value::Int(0))));
            assert_eq!(places(&marks, ANNA).1, [1000]);
        }
    }

    #[test]
    fn a_person_is_held_for_as_long_as_one_place_of_theirs_is() {
        let (mut marks, mut forgotten) = (Marks::default(), Forgotten::default());
        let notes = Value::List(vec![row(7, ANNA)].into());
        let in_notes = vec![format!("name:notes:{}", Value::Id([7; 16]).key())];
        // The last place taken out, the person is held no more; so is one whose places were all in the state, when
        // the state is to be looked through again.
        marks.add(&mut forgotten, &notes, "name:notes");
        marks.take(&notes, "name:notes");
        assert!(!marks.holds(&key(ANNA)));
        marks.add(&mut forgotten, &notes, "name:notes");
        marks.clear_state();
        assert!(!marks.holds(&key(ANNA)));

        // All of a person's events let go of, the person stays for what else is held of them: found among the
        // people, when they are fewer than the places that go.
        marks.add(&mut forgotten, &notes, "name:notes");
        for seq in 1..=3 {
            marks.add_event(&mut forgotten, &event(seq, of(ANNA, Value::Int(seq))));
        }
        assert!(marks.drop_log_up_to(3, true).is_some());
        assert_eq!(places(&marks, ANNA), (in_notes.clone(), vec![]));
        // And found by the places, when the people are more, with more places than are freed where they are.
        for seq in 4..=43 {
            marks.add_event(&mut forgotten, &event(seq, of(ANNA, Value::Int(seq))));
        }
        for other in 10..70 {
            marks.add(&mut forgotten, &row(other, [other; 16]), &format!("msg:m{other}"));
        }
        assert!(marks.drop_log_up_to(43, true).is_some());
        assert_eq!(places(&marks, ANNA), (in_notes, vec![]));
        assert!(marks.holds(&key([10; 16])) && marks.log().after(0).is_empty());

        // An event older than a person's last, looked through after the ones a checkpoint stands for were kept, is
        // put where it is in their order, and one looked through twice is there once.
        for seq in [2, 5, 8] {
            marks.add_event(&mut forgotten, &event(seq, of(BRUNO, Value::Int(seq))));
        }
        marks.keep_log_up_to(Some(5), &mut forgotten);
        for seq in [3, 5, 4, 3] {
            marks.add_event(&mut forgotten, &event(seq, of(BRUNO, Value::Int(seq))));
        }
        assert_eq!(places(&marks, BRUNO).1, [2, 3, 4, 5]);
        let brunos: Vec<String> = [2, 3, 4, 5].iter().map(|seq| format!("log:{seq}")).collect();
        assert_eq!(said(&marks.log(), 0), [(key(BRUNO), brunos)]);
    }

    // Many people, each at an event the archive takes and some at a later one too: the places taken are nobody's
    // from the moment they are, and each person's own lets go of theirs as they are gone through, a thousand at a
    // time, whatever is done meanwhile.
    #[test]
    fn the_places_the_archive_took_are_nobody_s_at_once_and_are_gone_through_at_the_ends_of_turns() {
        // The person an event is of, by its number.
        let who = |n: usize| {
            let mut who = [0u8; 16];
            who[..8].copy_from_slice(&(n + 1).to_be_bytes());
            who
        };
        let seq = |n: usize| i64::try_from(n).unwrap();
        let (mut marks, mut forgotten) = (Marks::default(), Forgotten::default());
        let people = 2 * AT_A_TIME + 300;
        // Each person is at an event of their own, and each of the first ten at two rows of one more: the archive
        // takes them all. One person in two is at an event after those too, and one who is not has a value in the
        // state.
        let taken = seq(people + 10);
        let later = |n: usize| taken + 1 + seq(n);
        for n in 0..people {
            marks.add_event(&mut forgotten, &event(seq(n) + 1, of(who(n), Value::Int(1))));
        }
        for n in 0..10 {
            let rows = Value::List(vec![row(1, who(n)), row(2, who(n))].into());
            marks.add_event(&mut forgotten, &event(seq(people + n) + 1, rows));
        }
        for n in (0..people).step_by(2) {
            marks.add_event(&mut forgotten, &event(later(n), of(who(n), Value::Int(2))));
        }
        marks.add(&mut forgotten, &of(who(3), Value::Int(9)), "name:kept");
        let (taken_places, later_places) = (people + 20, people.div_ceil(2));
        // Each person's own holds an event once, however many places of theirs are in it.
        let taken_events = people + 10;
        let own = |marks: &Marks| marks.by_person.values().map(|places| places.events.len()).sum::<usize>();
        let left = |marks: &Marks| marks.going.as_ref().map(|going| going.places.len() - going.done);
        // The turn that added them ends: nothing is to go through, and what it added is counted no more.
        assert!(marks.let_go_of_some().is_none() && !marks.going_through());

        assert!(marks.drop_log_up_to(taken, false).is_none(), "nothing is let go of whole, so nothing is to be freed");
        // Nothing was gone through, and the places are nobody's: who was at those alone is held no more, who is at a
        // later one too is at that one alone, and the log's list holds the later ones alone.
        assert_eq!(
            (left(&marks), own(&marks), marks.by_person.len()),
            (Some(taken_places), taken_events + later_places, people)
        );
        for n in 0..people {
            let at = if n % 2 == 0 { vec![later(n)] } else { vec![] };
            assert_eq!((marks.holds(&key(who(n))), places(&marks, who(n)).1), (n % 2 == 0 || n == 3, at), "person {n}");
        }
        assert_eq!(said(&marks.log(), 0).len(), later_places);
        // The end of a turn that added nothing goes through a thousand: each of the people at them lets go of all
        // that the archive took, the first ten of three, and those at nothing else go, but the one in the state.
        assert!(marks.let_go_of_some().is_none());
        assert_eq!(
            (left(&marks), own(&marks), marks.by_person.len()),
            (
                Some(taken_places - AT_A_TIME),
                taken_places + later_places - AT_A_TIME - 20,
                people - (AT_A_TIME / 2 - 1)
            )
        );
        assert_eq!(places(&marks, who(3)), (vec!["name:kept".to_string()], vec![]));
        // A turn that adds places goes through as many more. In it one who was gone through comes back, one who was
        // not is forgotten and another is at a new event, and others come: with what it added, all but one of the
        // places left are gone through, where a thousand alone would have left more.
        let to_add = taken_places - 2 * AT_A_TIME - 1;
        marks.add_event(&mut forgotten, &event(3 * taken, of(who(1), Value::Int(3))));
        marks.forget(&key(who(people - 2)), 3 * taken);
        marks.add_event(&mut forgotten, &event(3 * taken + 1, of(who(people - 1), Value::Int(3))));
        for n in 2..to_add {
            marks.add_event(&mut forgotten, &event(3 * taken + seq(n), of(who(people + n), Value::Int(3))));
        }
        assert!(marks.let_go_of_some().is_none());
        assert_eq!(left(&marks), Some(1));
        assert!(marks.let_go_of_some().is_some(), "they are all gone through, and what they were is to be freed");
        assert!(marks.let_go_of_some().is_none() && !marks.going_through());
        // The people at a later event but the one forgotten, the one in the state, the two who came back or went
        // on, and those who came.
        let held = later_places - 1 + 1 + 2 + (to_add - 2);
        assert_eq!((own(&marks), marks.by_person.len()), (held - 1, held));
        assert_eq!(places(&marks, who(1)).1, [3 * taken]);
        assert_eq!(places(&marks, who(people - 1)).1, [3 * taken + 1]);
        assert!(!marks.holds(&key(who(people - 2))) && !marks.holds(&key(who(5))) && marks.holds(&key(who(3))));

        // An event the archive took that comes again while the places are gone through is a place like another.
        assert!(marks.drop_log_up_to(taken + 4, false).is_none() && marks.going_through());
        marks.add_event(&mut forgotten, &event(2, of(who(7), Value::Int(4))));
        assert!(!marks.going_through());
        assert_eq!((marks.holds(&key(who(7))), places(&marks, who(7)).1), (true, vec![2]));
        assert_eq!(
            (marks.holds(&key(who(0))), marks.holds(&key(who(2))), marks.holds(&key(who(4)))),
            (false, false, true)
        );
        assert!(marks.let_go_of_some().is_none());
        // What the archive takes while some are left to go through follows them, and they are not hurried; nor are
        // they when it is asked again for what it took.
        assert!(marks.drop_log_up_to(taken + 8, false).is_none());
        assert_eq!((left(&marks), marks.taken()), (Some(3), taken + 8));
        assert!(marks.drop_log_up_to(taken + 12, false).is_none());
        assert!(marks.drop_log_up_to(taken + 6, false).is_none());
        assert_eq!((left(&marks), marks.taken()), (Some(5), taken + 12));
        assert!(!marks.holds(&key(who(7))) && !marks.holds(&key(who(10))) && marks.holds(&key(who(12))));
        let before = marks.by_person.len();
        assert!(marks.let_go_of_some().is_some());
        assert_eq!((left(&marks), marks.by_person.len()), (None, before - 5));
        // A world that does it all where it is asked goes through what was left, too.
        assert!(marks.drop_log_up_to(taken + 16, false).is_none() && marks.going_through());
        assert!(marks.drop_log_up_to(taken + 16, true).is_some() && !marks.going_through());
        assert_eq!(marks.by_person.len(), before - 7);
        assert!(!marks.holds(&key(who(14))) && marks.holds(&key(who(16))));
        // And what is left to go through is nothing once all is looked through again.
        assert!(marks.drop_log_up_to(taken + 20, false).is_none() && marks.going_through());
        marks.keep_log_up_to(None, &mut forgotten);
        assert!(!marks.going_through() && marks.by_person.is_empty() && !marks.holds(&key(who(20))));
    }

    // The marks as they were kept before the places in the log had an order: of each person, every place as a text,
    // in one set. What was done with them then is what the marks are to give now.
    #[derive(Default)]
    struct AsTexts(std::collections::BTreeMap<String, std::collections::BTreeSet<String>>);

    impl AsTexts {
        fn add(&mut self, value: &Value, domain: &str) {
            each_mark(value, domain, &mut |person, place| {
                self.0.entry(person).or_default().insert(place);
            });
        }

        fn take(&mut self, value: &Value, domain: &str) {
            each_mark(value, domain, &mut |person, place| {
                if let Some(places) = self.0.get_mut(&person) {
                    places.remove(&place);
                }
            });
            self.keep(|_| true);
        }

        fn keep(&mut self, keeps: impl Fn(&str) -> bool) {
            for places in self.0.values_mut() {
                places.retain(|place| keeps(place));
            }
            self.0.retain(|_, places| !places.is_empty());
        }

        // What a checkpoint said of the log after an event: the places in it, of each person who has any.
        fn said(&self, after: i64) -> Said {
            let later = |place: &&String| in_log(place).is_some_and(|(seq, _)| seq > after);
            let people =
                self.0.iter().map(|(person, places)| (person.clone(), places.iter().filter(later).cloned().collect()));
            people.filter(|(_, places): &(String, Vec<String>)| !places.is_empty()).collect()
        }

        // The marks say of some people, and of the log after an event, what these say.
        fn agree(&self, marks: &Marks, people: &[String], after: i64, why: &str) {
            assert_eq!(said(&marks.log(), 0), self.said(0), "{why}");
            assert_eq!(said(&marks.log(), after), self.said(after), "{why}, after {after}");
            for person in people {
                assert_eq!(marks.holds(person), self.0.contains_key(person), "{why}, {person}");
                let mut now: Vec<String> = marks.held(person).map(str::to_string).collect();
                now.sort_unstable();
                assert_eq!((now, marks.events(person).collect()), self.places(person), "{why}, {person}");
            }
            // Once the places the archive took are all gone through, each person's own holds what these say and no
            // more, and nobody is kept of whom nothing is left.
            if marks.going.is_none() {
                assert_eq!(marks.by_person.len(), self.0.len(), "{why}");
                for (person, places) in &marks.by_person {
                    let (held, events) = self.places(person);
                    assert_eq!((places.held.len(), places.events.len()), (held.len(), events.len()), "{why}, {person}");
                }
            }
        }

        fn places(&self, person: &str) -> (Vec<String>, Vec<i64>) {
            let all = self.0.get(person).into_iter().flatten();
            let (in_events, held): (Vec<&String>, Vec<&String>) = all.partition(|place| in_log(place).is_some());
            let mut events: Vec<i64> = in_events.iter().filter_map(|place| Some(in_log(place)?.0)).collect();
            events.sort_unstable();
            events.dedup();
            (held.into_iter().cloned().collect(), events)
        }
    }

    // Numbers in no order, the same at each run.
    struct Dice(u64);

    impl Dice {
        fn below(&mut self, below: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 % below as u64).unwrap()
        }

        fn who(&mut self, people: u8) -> [u8; 16] {
            [1 + u8::try_from(self.below(usize::from(people))).unwrap(); 16]
        }

        fn event_up_to(&mut self, last: i64) -> i64 {
            i64::try_from(self.below(usize::try_from(last).unwrap() + 1)).unwrap()
        }
    }

    // Some of the places the archive took gone through, as at the end of a turn: what they were is to be freed once
    // they all are, and not before. Whether some are left.
    fn a_turn_ends(marks: &mut Marks, some: usize) -> bool {
        let left = marks.going.as_ref().map(|going| going.places.len() - going.done);
        let freed = marks.let_go_some(some).is_some();
        assert_eq!(freed, left.is_some_and(|left| left <= some), "{left:?} places left, {some} gone through");
        left.is_some_and(|left| left > some)
    }

    // Whatever is done with them, in whatever order, the marks say what the texts in no order said: who is held, the
    // places of each, the events of each, and what a checkpoint says of the log after any event; and what was held of
    // the log at a moment says what it said then, whatever was done since.
    fn as_the_texts_said(people: u8, steps: usize, seed: u64, whole: bool) {
        let mut dice = Dice(seed);
        let (mut marks, mut texts, mut forgotten) = (Marks::default(), AsTexts::default(), Forgotten::default());
        let mut in_state: Vec<(Value, String)> = Vec::new();
        let mut held: Vec<(LogMarks, i64, Said)> = Vec::new();
        let (mut last, mut archived, mut most, mut partly) = (0i64, 0i64, 0, 0);
        let mut events: Vec<Event> = Vec::new();
        let all: Vec<String> = (1..=people).map(|who| key([who; 16])).collect();
        let in_log_of = |texts: &AsTexts| texts.said(0).iter().map(|(_, places)| places.len()).sum::<usize>();
        for step in 0..steps {
            match dice.below(100) {
                // An event: the next, the last once more, or one before; with a value of two people, or a few rows.
                0..=59 => {
                    let seq = match dice.below(12) {
                        0 => last.max(1),
                        1 => 1 + dice.event_up_to(last),
                        _ => last + 1,
                    };
                    last = last.max(seq);
                    let mut rows = |n: usize| {
                        let rows = (0..n).map(|_| row(u8::try_from(dice.below(250)).unwrap(), dice.who(people)));
                        Value::List(rows.collect::<Vec<_>>().into())
                    };
                    let mut made = event(seq, Value::None);
                    if seq % 3 == 0 {
                        (made.args, made.writes) = (rows(1 + step % 3), rows(step % 2));
                    } else {
                        made.args = of(dice.who(people), of(dice.who(people), Value::Int(seq)));
                    }
                    marks.add_event(&mut forgotten, &made);
                    texts.add(&made.args, &format!("log:{seq}"));
                    texts.add(&made.writes, &format!("log:{seq}"));
                    events.push(made);
                }
                // A value of the state, or of a message that waits, comes; and one goes.
                60..=69 => {
                    let domain = if step % 2 == 0 { "name:notes".to_string() } else { format!("msg:m{step}") };
                    let value = Value::List(vec![row(u8::try_from(step % 250).unwrap(), dice.who(people))].into());
                    marks.add(&mut forgotten, &value, &domain);
                    texts.add(&value, &domain);
                    in_state.push((value, domain));
                }
                70..=76 if !in_state.is_empty() => {
                    let (value, domain) = in_state.swap_remove(dice.below(in_state.len()));
                    marks.take(&value, &domain);
                    texts.take(&value, &domain);
                }
                // A person is forgotten, one in a few hundred at a time.
                77..=80 if dice.below(200) < usize::from(people) => {
                    let person = key(dice.who(people));
                    marks.forget(&person, last);
                    texts.0.remove(&person);
                }
                // The archive takes a few events more, or is asked again for those it took.
                81..=88 => {
                    let until =
                        if dice.below(6) == 0 { dice.event_up_to(archived) } else { archived + dice.event_up_to(5) };
                    archived = archived.max(until).min(last);
                    let before = in_log_of(&texts);
                    texts.keep(|place| in_log(place).is_none_or(|(seq, _)| seq > until));
                    let freed = marks.drop_log_up_to(until, whole).is_some();
                    // All of it done there, something is freed when something went, and nothing is left to do.
                    let went = in_log_of(&texts) < before;
                    assert!(!whole || freed == went && marks.going.is_none(), "seed {seed}, step {step}");
                }
                // The state is to be looked through again; or everything but the events a checkpoint stands for.
                89..=90 => {
                    marks.clear_state();
                    texts.keep(|place| !place.starts_with("name:"));
                    in_state.retain(|(_, domain)| !domain.starts_with("name:"));
                }
                // Then the events in memory are looked through again, the last ones the checkpoint stands for too.
                91 if dice.below(3) == 0 => {
                    let up_to = (dice.below(4) > 0).then(|| dice.event_up_to(last));
                    marks.keep_log_up_to(up_to, &mut forgotten);
                    texts.keep(|place| in_log(place).is_some_and(|(seq, _)| up_to.is_some_and(|up_to| seq <= up_to)));
                    in_state.clear();
                    let from = up_to.map_or(0, |up_to| up_to - dice.event_up_to(8).min(up_to));
                    for made in events.iter().filter(|made| made.seq > from) {
                        marks.add_event(&mut forgotten, made);
                        texts.add(&made.args, &format!("log:{}", made.seq));
                        texts.add(&made.writes, &format!("log:{}", made.seq));
                    }
                }
                // The log is held as it is, for a checkpoint that is written later.
                _ => {
                    let after = dice.event_up_to(last);
                    held.push((marks.log(), after, texts.said(after)));
                    if held.len() > 6 {
                        held.remove(0);
                    }
                }
            }
            // A turn ends, now and then, and goes through a few of the places the archive took, or none are left;
            // the last goes through them all.
            let some = if step + 1 == steps { usize::MAX } else { 1 + dice.below(3) };
            if some == usize::MAX || dice.below(4) == 0 {
                partly += usize::from(a_turn_ends(&mut marks, some));
            }
            if step % 20 == 0 || step % 7 == 0 && marks.going.is_some() || step + 1 == steps {
                let why = format!("seed {seed}, step {step}");
                texts.agree(&marks, &all, dice.event_up_to(last), &why);
                for (log, after, then) in &held {
                    assert_eq!(&said(log, *after), then, "{why}, what was held after {after}");
                }
                most = most.max(in_log_of(&texts));
            }
        }
        assert!(most > 1024, "seed {seed}: the log held {most} places at most, no more than a tree of two levels");
        // Where the places are gone through a few at a time, they were left partly gone through many times, with
        // everything else done meanwhile.
        assert!(whole || partly > 20, "seed {seed}: the places were left partly gone through {partly} times");
    }

    #[test]
    fn the_marks_say_what_the_texts_in_no_order_said_with_a_few_people() {
        for seed in 1..=3 {
            as_the_texts_said(5, 2500, seed, true);
            as_the_texts_said(5, 2500, seed, false);
        }
    }

    #[test]
    fn the_marks_say_what_the_texts_in_no_order_said_with_many_people() {
        for seed in 4..=6 {
            as_the_texts_said(240, 2500, seed, true);
            as_the_texts_said(240, 2500, seed, false);
        }
    }
}
