//! The keys a log's people's values are sealed with, when they are not beside it (docs/spec/log.md, "The keys that are
//! not there"): a log is not opened without them, since each of those values would read as forgotten and a person who
//! came back would be given another key, until they are put back, or said to be lost for good.

use super::keyfile::{Held, KeyFile};
use super::keys::{Keys, person_of, subjects_of};
use super::lock::{Held as Taken, Lock};
use super::restore::finish;
use super::store::{Checkpoint, Opened, Reading, Store, read_root};
use skelpy_core::log::event::{LOG_FORMAT, forgotten_in, int_of, text_of};
use skelpy_core::log::frame::frame_kind;
use skelpy_core::value::Value;
use skelpy_core::value::personal::Forgotten;
use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::time::Duration;

/// Whether a value holds one of a person's, sealed.
#[must_use]
pub fn holds_sealed(value: &Value) -> bool {
    value.any(&|item| matches!(item, Value::Locked(_)))
}

/// Whether the file beside a log of this root is not that of its keys, though people's values in it are sealed.
#[must_use]
pub fn are_lost(root: &Value, held: &Held) -> bool {
    root.field("sealed") == Some(&Value::Bool(true)) && held.from(text_of(root, "salt")).is_none()
}

/// The file of the keys of the log at a path, of this root, made when the log has none yet; none when they are lost, and
/// nothing is made.
///
/// # Errors
/// When the disk refuses, or the file does not read.
pub fn own_keys(log: &Path, root: &Value) -> std::io::Result<Option<KeyFile>> {
    let path = log.join("keys");
    if !path.exists() && are_lost(root, &Held::default()) {
        return Ok(None);
    }
    let keys = KeyFile::open(&path)?;
    Ok((!are_lost(root, keys.held())).then_some(keys))
}

/// Whether the file beside the log at a path is not that of its keys; a log that does not read is not known to have any.
#[must_use]
pub fn are_lost_of(log: &Path) -> bool {
    let root = read_root(log);
    root.is_some_and(|root| Held::read(&log.join("keys")).is_ok_and(|held| are_lost(&root, &held)))
}

/// Whom a log says it forgot: each person it ever forgot, with the event of their last forget, and whether they were
/// found in it again since. Its root and the checkpoint it is read from each say it as it was at their event. Each
/// forget among its frames says its people, by that event, and a frame after a person's last forget that holds a
/// value of theirs, sealed, finds them again. A forget is an event like another, and writes nothing else: the root
/// says it when it is next written, and until then the checkpoint and the events after it do.
#[must_use]
pub fn forgot(root: &Value, checkpoint: Option<&Checkpoint>, frames: &[Value]) -> Forgotten {
    let mut forgot = Forgotten::default();
    forgot.said_in(root, int_of(root, "seq"));
    if let Some(checkpoint) = checkpoint {
        forgot.said_in(&checkpoint.value, i64::try_from(checkpoint.seq).unwrap_or(i64::MAX));
    }
    for frame in frames.iter().filter(|frame| frame_kind(frame).is_empty()) {
        let seq = int_of(frame, "seq");
        if !forgot.is_empty() {
            frame.each(&mut |item| {
                if let Value::Locked(locked) = item {
                    for subject in subjects_of(&locked.subject, locked.until) {
                        let person = person_of(&subject);
                        if forgot.last(person).is_some_and(|last| last < seq) {
                            forgot.found(person);
                        }
                    }
                }
                true
            });
        }
        for person in forgotten_in(frame) {
            forgot.said(&person, seq, false);
        }
    }
    forgot
}

/// Whom a copy says it forgot as it takes the place of a log: what the copy says itself (`own`, of events up to
/// `last`), and everyone the log forgot, found again since or not, said forgotten by the copy's last event or by the
/// event of the log's forget, whichever is first. What the copy says of a forget at that event or after stands
/// (`Forgotten::said`), so one it holds a person come back from is theirs still. Of one it knows less of, it holds
/// nothing they gave after: had they come back, it was in events the copy is without. So a key of theirs from
/// before, which the log's forget deleted, is one a forget left in the log the copy becomes, wherever it is brought
/// from.
#[must_use]
pub fn put_back(own: &Forgotten, last: i64, log: &Forgotten) -> Forgotten {
    let mut says = own.clone();
    for back in [false, true] {
        for (person, at) in log.people(back) {
            says.said(person, at.min(last), false);
        }
    }
    says
}

/// The subjects of the keys a log's forgets left, which nothing is opened with: those made up to the event of their
/// person's last forget ([`forgot`]), as a stop leaves them between a forget's event and its keys, or a file of keys
/// kept from before a forget and put back; and, of a key that does not say when it was made, as a build before
/// format 6 left it, the one of a person a forget among the frames names for whom no frame after it seals a value.
#[must_use]
pub fn left_by_forgets(keys: &Keys, forgot: &Forgotten, frames: &[Value]) -> Vec<String> {
    let mut left = keys.from_before(forgot);
    if forgot.is_empty() || !keys.any_undated() {
        return left;
    }
    let mut gone: HashSet<String> = HashSet::new();
    for frame in frames.iter().filter(|frame| frame_kind(frame).is_empty()) {
        if !gone.is_empty() {
            frame.each(&mut |item| {
                if let Value::Locked(locked) = item {
                    for subject in subjects_of(&locked.subject, locked.until) {
                        gone.remove(person_of(&subject));
                    }
                }
                true
            });
        }
        gone.extend(forgotten_in(frame));
    }
    let undated = gone.iter().flat_map(|person| keys.held_of(person)).filter(|subject| keys.from(subject) == 0);
    left.extend(undated);
    left
}

/// The keys the forgets of a log left ([`left_by_forgets`]) deleted, before anything of the log is opened with them, so
/// what is sealed with them, in the log, in its archive, or in a copy, stays forgotten: how many.
///
/// # Errors
/// When the disk refuses.
pub fn old_deleted(keys: &mut KeyFile, opened: &Opened) -> std::io::Result<usize> {
    let forgot = forgot(&opened.root, opened.checkpoint.as_ref(), &opened.frames);
    deleted(keys, &forgot, &opened.frames)
}

/// The keys these forgets left, deleted ([`old_deleted`]).
///
/// # Errors
/// When the disk refuses.
pub fn deleted(keys: &mut KeyFile, forgot: &Forgotten, frames: &[Value]) -> std::io::Result<usize> {
    let old = left_by_forgets(keys.keys(), forgot, frames);
    if !old.is_empty() {
        keys.delete(&old.iter().map(String::as_str).collect::<Vec<_>>())?;
    }
    Ok(old.len())
}

/// What is said of a log whose keys are lost.
#[must_use]
pub fn lost(log: &Path) -> String {
    let shown = log.display();
    format!(
        "{shown}: the values of the people in it are sealed with keys that are not in {}, and each would read as forgotten. Put back the file keys that was there, which no copy of the log holds; when it is lost for good, the command forget lost-keys goes on without it",
        log.join("keys").display()
    )
}

/// The people with a value in these frames of a log that no key opens, for no reason the log gives: neither one it
/// forgot and did not find again since ([`forgot`]), nor kept for a time that ended by `now`. An event before `from`,
/// whose keys were given up as lost, is passed over.
#[must_use]
pub fn without_key(frames: &[Value], keys: &Keys, forgot: &Forgotten, from: i64, now: i64) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    for frame in frames.iter().filter(|frame| frame_kind(frame).is_empty()) {
        if int_of(frame, "seq") < from {
            continue;
        }
        frame.each(&mut |item| {
            if let Value::Locked(locked) = item
                && locked.until.is_none_or(|until| until > now)
            {
                let subjects = subjects_of(&locked.subject, locked.until);
                let missing = subjects.iter().filter(|subject| keys.get(subject).is_none());
                found.extend(missing.map(|subject| person_of(subject).to_string()));
            }
            true
        });
    }
    found.retain(|person| !forgot.contains(person));
    found
}

/// Keys given up as lost: whose values were sealed with them, and the last event that holds any.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GivenUp {
    /// How many people.
    pub people: usize,
    /// The number of the last event of the log.
    pub last: i64,
}

/// A log whose keys are lost for good opened from now on without them, with the file beside it as that of its keys from
/// the next event on: what was sealed before reads as forgotten. None when its keys are there, and nothing is done.
///
/// # Errors
/// When a process holds the log, it does not read, or the disk refuses.
pub fn give_up(log: &Path, now: i64) -> Result<Option<GivenUp>, String> {
    let shown = log.display();
    let own = |err: std::io::Error| format!("{shown}: {err}");
    if !log.join("root").exists() && !log.join("restored").is_dir() {
        return Err(format!("no log at {shown}"));
    }
    let _lock = Lock::take(log, Duration::ZERO).map_err(|held| match held {
        Taken::By(_) => format!("{shown} is open in another process; stop it first"),
        Taken::Io(err) => own(err),
    })?;
    finish(log).map_err(own)?;
    let (_store, opened) = Store::open(log, Reading::Look).map_err(|err| format!("{shown}: {err}"))?;
    let mut keys = KeyFile::open(&log.join("keys")).map_err(own)?;
    // A log of an earlier format does not say that it holds sealed values: a file of its keys that never held one does.
    let earlier =
        int_of(&opened.root, "format") < LOG_FORMAT && keys.held().is_new() && opened.frames.iter().any(holds_sealed);
    if !are_lost(&opened.root, keys.held()) && !earlier {
        return Ok(None);
    }
    let last = opened.last_seq();
    // A forget the log holds has forgotten its people, whether or not a stop left its keys.
    let said = forgot(&opened.root, opened.checkpoint.as_ref(), &opened.frames);
    let people = without_key(&opened.frames, keys.keys(), &said, 0, now).len();
    keys.is_of(text_of(&opened.root, "salt"), last + 1).and_then(|()| keys.sync()).map_err(own)?;
    Ok(Some(GivenUp { people, last }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use skelpy_core::log::event::record;
    use skelpy_core::value::Locked;
    use std::sync::Arc;

    fn id(n: u8) -> Value {
        Value::Id([n; 16])
    }

    // An event of the log, as a frame: one that forgets these people, and holds a value of those, sealed.
    fn frame(seq: i64, forgets: &[u8], holds: &[u8]) -> Value {
        let forgot = record(vec![
            ("op", Value::text("forgot")),
            ("args", Value::List(forgets.iter().map(|n| id(*n)).collect::<Vec<_>>().into())),
        ]);
        let sealed = |n: &u8| Value::Locked(Arc::new(Locked { subject: id(*n), sealed: vec![0; 28], until: None }));
        record(vec![
            ("seq", Value::Int(seq)),
            ("name", Value::text("turn")),
            ("args", Value::List(holds.iter().map(sealed).collect::<Vec<_>>().into())),
            ("schedule", Value::List(if forgets.is_empty() { Vec::new() } else { vec![forgot] }.into())),
        ])
    }

    // What a root and a checkpoint say of whom the log forgot: those whose forget is done, and those found again
    // since, each with the event of their last forget.
    fn says(seq: i64, forgotten: &[(u8, i64)], returned: &[(u8, i64)]) -> Value {
        let pairs = |people: &[(u8, i64)]| {
            let pair =
                |(n, at): &(u8, i64)| Value::List(vec![Value::text(id(*n).key().as_str()), Value::Int(*at)].into());
            Value::List(people.iter().map(pair).collect::<Vec<_>>().into())
        };
        record(vec![("seq", Value::Int(seq)), ("forgotten", pairs(forgotten)), ("returned", pairs(returned))])
    }

    // As one written before a log said the event of each forget names them: the people alone.
    fn list(seq: i64, people: &[u8]) -> Value {
        let people: Vec<Value> = people.iter().map(|n| Value::text(id(*n).key().as_str())).collect();
        record(vec![("seq", Value::Int(seq)), ("forgotten", Value::List(people.into()))])
    }

    fn checkpoint(seq: u64, value: Value) -> Checkpoint {
        Checkpoint { n: seq, seq, value }
    }

    // Of each of these people: the event of their last forget, and whether their forget is done still.
    fn held(forgot: &Forgotten, people: &[u8]) -> Vec<Option<(i64, bool)>> {
        let of = |n: &u8| forgot.last(&id(*n).key()).map(|at| (at, forgot.contains(&id(*n).key())));
        people.iter().map(of).collect()
    }

    fn keys(held: &[(u8, i64)]) -> Keys {
        let mut keys = Keys::new();
        for (n, from) in held {
            keys.adopt(&id(*n).key(), &"7".repeat(64), *from);
        }
        keys
    }

    fn people(subjects: Vec<String>, of: &[u8]) -> bool {
        let mut subjects = subjects;
        subjects.sort();
        let mut want: Vec<String> = of.iter().map(|n| id(*n).key()).collect();
        want.sort();
        subjects == want
    }

    #[test]
    fn a_log_says_whom_it_forgot_by_its_root_its_checkpoint_and_its_events_each_by_their_last_forget() {
        // The root names 1 and 2, and says that 6 came back after the fourth event forgot them. The checkpoint, which
        // is newer, names 2 by a later forget, and 3; it no longer names 1 as one whose forget is done, who came
        // back. The events after it forget 3 again, hold a value of 4, whom nobody forgot, then forget 1 and 5, and
        // the last holds a value of 2.
        let root = says(6, &[(1, 2), (2, 3)], &[(6, 4)]);
        let newer = checkpoint(9, says(0, &[(2, 8), (3, 7)], &[(1, 2)]));
        let frames = [frame(11, &[3], &[]), frame(12, &[], &[4]), frame(13, &[1, 5], &[]), frame(14, &[], &[2])];
        let forgot = forgot(&root, Some(&newer), &frames);
        let want = [Some((13, true)), Some((8, false)), Some((11, true)), None, Some((13, true)), Some((4, false))];
        assert_eq!(held(&forgot, &[1, 2, 3, 4, 5, 6]), want);
        // Whichever of the two is asked first, and whichever is the newer, the same is held: the last forget said of
        // a person counts, and of that one, that they came back when either says so.
        let older = checkpoint(5, says(0, &[(2, 8), (3, 7)], &[(1, 2)]));
        assert_eq!(super::forgot(&root, Some(&older), &frames), forgot);
        let swapped = super::forgot(&newer.value, Some(&checkpoint(6, root.clone())), &frames);
        assert_eq!(swapped, forgot);
        // What the root says alone is held, with no checkpoint and no event to say it.
        assert_eq!(
            held(&super::forgot(&root, None, &[]), &[1, 2, 6]),
            [Some((2, true)), Some((3, true)), Some((4, false))]
        );
        assert!(super::forgot(&says(6, &[], &[]), None, &[frame(7, &[], &[1])]).is_empty());
        assert_eq!(super::forgot(&root, None, &[]).names(), [id(1).key(), id(2).key()]);
    }

    #[test]
    fn a_value_of_a_person_finds_them_again_only_in_an_event_after_their_last_forget() {
        // 1 was forgotten by the fifth event: the values the events up to it hold of them were sealed before, and the
        // one the fifth itself holds, with its call. The sixth finds them again. 2 is forgotten by the seventh, which
        // holds a value of theirs, and by nothing found since.
        let frames = [frame(4, &[], &[1]), frame(5, &[1], &[1]), frame(6, &[], &[1]), frame(7, &[2], &[2])];
        let all = forgot(&says(0, &[], &[]), None, &frames);
        assert_eq!(held(&all, &[1, 2]), [Some((5, false)), Some((7, true))]);
        assert_eq!(held(&forgot(&says(0, &[], &[]), None, &frames[..2]), &[1]), [Some((5, true))]);
        // A root written since names them by the same event: the events it is of find nobody it says forgotten.
        let root = says(7, &[(1, 5)], &[]);
        assert_eq!(held(&forgot(&root, None, &frames[..2]), &[1]), [Some((5, true))]);
    }

    #[test]
    fn a_root_that_names_its_people_alone_has_forgotten_each_by_its_own_event() {
        // As a log written before each forget was said with its event: the root of the sixth names 1 and 2, and the
        // checkpoint of the ninth names 2 and 3.
        let frames = [frame(11, &[3], &[]), frame(12, &[], &[1])];
        let forgot = forgot(&list(6, &[1, 2]), Some(&checkpoint(9, list(0, &[2, 3]))), &frames);
        assert_eq!(held(&forgot, &[1, 2, 3]), [Some((6, false)), Some((9, true)), Some((11, true))]);
    }

    #[test]
    fn the_keys_a_forget_left_are_those_made_up_to_its_event_and_one_made_since_is_not() {
        let frames = [frame(11, &[3], &[]), frame(12, &[], &[4]), frame(13, &[1], &[])];
        let forgot =
            forgot(&says(6, &[(1, 2), (2, 5)], &[(7, 4)]), Some(&checkpoint(9, says(0, &[(2, 9)], &[]))), &frames);
        // Of 1: made before the last forget. Of 2: made for the event of their forget, and of 6, the same, who is not
        // forgotten. Of 3: made for the event after their forget, as they came back. Of 4: nobody forgot them. Of 7,
        // who came back: the one made before their forget, which a file kept from then brings.
        let held = keys(&[(1, 12), (2, 9), (6, 9), (3, 12), (4, 2), (7, 3)]);
        assert!(people(left_by_forgets(&held, &forgot, &frames), &[1, 2, 7]));
        // One made for the very event of the forget is left by it; one made for the next is not, though the log was
        // written on for long before its person came back with it.
        let held = keys(&[(1, 14), (2, 10), (3, 11), (7, 5)]);
        assert!(people(left_by_forgets(&held, &forgot, &frames), &[3]));
        assert!(left_by_forgets(&held, &Forgotten::default(), &frames).is_empty(), "a log that forgot nobody");
    }

    #[test]
    fn a_key_that_does_not_say_its_event_is_one_a_forget_left_unless_an_event_after_it_holds_a_value_of_its_person() {
        // A build before format 6 kept no event with a key. 1 was forgotten and nothing of them came after; 2 was
        // forgotten and came back, so the key is the one they were given then; 3 gave a value and was forgotten
        // after it; 4 was named by the root alone, which says no event of their forget: their key is left be.
        let frames = [frame(4, &[1, 2], &[]), frame(5, &[], &[2, 3]), frame(6, &[3], &[]), frame(7, &[], &[5])];
        let forgot = forgot(&list(3, &[4]), None, &frames);
        let held = keys(&[(1, 0), (2, 0), (3, 0), (4, 0), (5, 0)]);
        assert!(people(left_by_forgets(&held, &forgot, &frames), &[1, 3]));
        // A key that says its event is told by it, whatever the events after hold.
        let held = keys(&[(2, 4), (3, 7)]);
        assert!(people(left_by_forgets(&held, &forgot, &frames), &[2]));
    }
}
