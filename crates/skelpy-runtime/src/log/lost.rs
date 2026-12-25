//! The keys a log's people's values are sealed with, when they are not beside it (docs/spec/log.md, "The keys that are
//! not there"): a log is not opened without them, since each of those values would read as forgotten and a person who
//! came back would be given another key, until they are put back, or said to be lost for good.

use super::keyfile::{Held, KeyFile, read_forgets};
use super::keys::{Keys, person_of, subjects_of};
use super::lock::{Held as Taken, Lock};
use super::restore::finish;
use super::store::{Reading, Store, read_root};
use skelpy_core::log::event::{LOG_FORMAT, event_from, forgotten_by, int_of, text_of, texts_of};
use skelpy_core::log::frame::frame_kind;
use skelpy_core::value::Value;
use std::collections::BTreeSet;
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

/// The keys of people the log had forgotten when this root was written, of a file kept from before their forget and put
/// back, deleted again, so what is sealed with them, in the archive or in a copy, stays forgotten: how many.
///
/// # Errors
/// When the disk refuses.
pub fn old_deleted(keys: &mut KeyFile, root: &Value) -> std::io::Result<usize> {
    let old = keys.keys().from_before(&texts_of(root.field("forgotten")), int_of(root, "seq"));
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
        "{shown}: the values of the people in it are sealed with keys that are not in {}, and each would read as forgotten. Put back the file keys that was there, which no copy of the log holds; when it is lost for good, skelpy forget lost-keys <file.sky> goes on without it",
        log.join("keys").display()
    )
}

/// The people with a value in these frames of a log that no key opens, for no reason the log gives: neither among those
/// `forgotten` nor forgotten by an event, nor kept for a time that ended by `now`. An event before `from`, whose keys
/// were given up as lost, is passed over.
#[must_use]
pub fn without_key(
    frames: &[Value],
    keys: &Keys,
    forgotten: impl IntoIterator<Item = String>,
    from: i64,
    now: i64,
) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    let mut gone: BTreeSet<String> = forgotten.into_iter().collect();
    for frame in frames.iter().filter(|frame| frame_kind(frame).is_empty()) {
        gone.extend(forgotten_by(&event_from(frame)));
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
    found.retain(|person| !gone.contains(person));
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
    // A forget begun that the log holds has forgotten its people, whether or not a stop left it to be finished.
    let begun = read_forgets(&log.join("forgets")).map_err(own)?;
    let begun = begun.into_iter().filter(|(_, seq)| *seq <= last).map(|(person, _)| person);
    let forgotten = texts_of(opened.root.field("forgotten")).into_iter().chain(begun);
    let people = without_key(&opened.frames, keys.keys(), forgotten, 0, now).len();
    keys.is_of(text_of(&opened.root, "salt"), last + 1).and_then(|()| keys.sync()).map_err(own)?;
    Ok(Some(GivenUp { people, last }))
}
