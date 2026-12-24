//! A copy put back in place of a log (docs/spec/log.md, "A copy put back"), while nothing holds the log: a copy of a
//! store, or a log the first build wrote, which is taken over as it is put back. The keys of the people stay the log's
//! own: a copy holds none, and a person forgotten since the copy was made stays forgotten.
//!
//! The copy is made whole beside the log and then moved into it at one step, as its folder `restored`: before that step
//! the log is as it was, and after it the copy is the log, whose parts this process, or the next that writes to the log,
//! moves to their places.

use super::keyfile::{KeyFile, read_forgets, write_forgets};
use super::lock::{Held, Lock, holder};
use super::store::{Reading, Store, copy_dir, read_root, write_root};
use super::takeover::{key_bytes, take_over, take_over_copy};
use crate::disk::{self, sync_dir};
use skelpy_core::value::{Rec, Value};
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

/// The folder of a log a copy waits in to take the place of its parts, once it is whole and on the disk.
pub(super) const RESTORED: &str = "restored";

// The parts of a store a copy replaces: what it holds, and not its keys, its lock, or who holds it.
const PARTS: [&str; 4] = ["segments", "checkpoints", "archive", "root"];

// A file of `restored` that says the copy has no archive, so the log's own goes.
const NO_ARCHIVE: &str = "no-archive";

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// What a restore a stop cut left, finished: a copy whole in the log's folder takes the place of its parts, each moved
/// there once, and what is left aside is taken away. A log no restore was cut of costs a look at its folder.
///
/// # Errors
/// When the disk refuses; what is left is finished by the next that asks.
pub fn finish(log: &Path) -> io::Result<()> {
    finish_earlier(log)?;
    let from = log.join(RESTORED);
    if !from.is_dir() {
        return Ok(());
    }
    if from.join(NO_ARCHIVE).is_file() {
        disk::remove_all(&log.join("archive"))?;
        disk::remove(&from.join(NO_ARCHIVE))?;
    }
    // The keys a copy of a format before today's was sealed with, as it was taken over, of all its events.
    let copied = from.join("keys");
    if copied.is_file() {
        let held = KeyFile::open(&copied)?;
        let mut keys = KeyFile::open(&log.join("keys"))?;
        for subject in held.keys().subjects() {
            if let Some(key) = held.keys().get(subject).and_then(key_bytes) {
                keys.insert(subject, &key, held.keys().from(subject))?;
            }
        }
        keys.sync()?;
        drop(held);
        disk::remove(&copied)?;
    }
    for part in PARTS {
        if from.join(part).exists() {
            disk::remove_all(&log.join(part))?;
            disk::rename(&from.join(part), &log.join(part))?;
        }
    }
    sync_dir(log)?;
    disk::remove_all(&from)?;
    sync_dir(log)
}

// A restore of a build before 0.7, which moved the log's own parts aside, each to its name and `.old`, and then the
// copy's from beside the log. One a stop cut between the two left the log without its root or its segments: it is
// finished from the copy, or, when the copy is gone, the log's own parts are put back.
fn finish_earlier(log: &Path) -> io::Result<()> {
    let old = |part: &str| with_suffix(&log.join(part), ".old");
    if !PARTS.iter().any(|part| old(part).exists()) {
        return Ok(());
    }
    let made = beside(log);
    let held = |part: &str| made.join(part).exists();
    let cut = !log.join("root").exists() || !log.join("segments").exists();
    // Its root and its segments moved, what is left of the copy is a checkpoint or an archive.
    let late = !held("root") && !held("segments") && (held("checkpoints") || held("archive"));
    if cut || late {
        let from_copy = held("root") || held("segments") || late;
        // The archive was moved last: while another part of the copy waits and no archive does, the copy has none.
        if from_copy && !held("archive") {
            disk::remove_all(&log.join("archive"))?;
        }
        for part in PARTS {
            if from_copy && held(part) {
                disk::remove_all(&log.join(part))?;
                disk::rename(&made.join(part), &log.join(part))?;
            } else if !from_copy && !log.join(part).exists() && old(part).exists() {
                disk::rename(&old(part), &log.join(part))?;
            }
        }
        sync_dir(log)?;
    }
    for part in PARTS {
        disk::remove_all(&old(part))?;
    }
    Ok(())
}

// The people the log has forgotten, by their hex: those its root says, and those of a forget its events hold whose keys
// a stop left, which are deleted now. Of a log that no longer opens, a forget begun is taken as one it holds.
fn forgotten_of(log: &Path, keys: &mut KeyFile) -> io::Result<BTreeSet<String>> {
    let mut forgotten: BTreeSet<String> = BTreeSet::new();
    if let Some(Value::List(people)) = read_root(log).and_then(|root| root.field("forgotten").cloned()) {
        forgotten.extend(people.iter().filter_map(|person| match person {
            Value::Text(hex) => Some(hex.to_string()),
            _ => None,
        }));
    }
    let begun = read_forgets(&log.join("forgets"))?;
    if begun.is_empty() {
        return Ok(forgotten);
    }
    let last = match Store::open(log, Reading::Peek) {
        Ok((_, opened)) => opened.last_seq(),
        Err(_) => i64::MAX,
    };
    let done: Vec<String> = begun.into_iter().filter(|(_, seq)| *seq <= last).map(|(person, _)| person).collect();
    keys.delete_people(&done)?;
    write_forgets(&log.join("forgets"), &[])?;
    forgotten.extend(done);
    Ok(forgotten)
}

/// A copy put back in place of the log at a path. A log the first build wrote is taken over first, so its people's
/// keys are in the store; a copy in the first build's form is taken over beside it.
///
/// # Errors
/// When a process holds the log, the copy is not there, or the disk refuses: the log is then as it was, or, once the
/// copy is whole in its folder, the copy's, which the next that writes to it finishes.
pub fn restore(log: &Path, copy: &Path) -> Result<(), String> {
    let shown = log.display();
    if let Some(held) = holder(log) {
        return Err(format!("{shown} is open in process {}; stop it first", held.pid));
    }
    if !copy.exists() {
        return Err(format!("no file {}", copy.display()));
    }
    take_over(log)?;
    let own = |err: io::Error| format!("{shown}: {err}");
    disk::make_dir(log).map_err(own)?;
    let _lock = Lock::take(log, std::time::Duration::ZERO).map_err(|held| match held {
        Held::By(_) => format!("{shown} is open in another process; stop it first"),
        Held::Io(err) => own(err),
    })?;
    finish(log).map_err(own)?;
    let mut own_keys = KeyFile::open(&log.join("keys")).map_err(own)?;
    let mut forgotten = forgotten_of(log, &mut own_keys).map_err(own)?;
    // The copy, as a store, beside the log.
    let made = beside(log);
    let trouble = |err: io::Error| format!("{}: {err}", made.display());
    disk::remove_all(&made).map_err(trouble)?;
    if copy.is_dir() {
        copy_dir(copy, &made).map_err(|err| format!("{}: {err}", made.display()))?;
    } else {
        let file = with_suffix(log, ".restoring.file");
        std::fs::copy(copy, &file).map_err(|err| format!("{}: {err}", file.display()))?;
        // A copy of a format before today's is sealed with the log's keys, and a person the log has forgotten since
        // stays forgotten.
        let people: Vec<String> = forgotten.iter().cloned().collect();
        let taken = take_over_copy(&file, own_keys.keys(), &people);
        let kept = taken.as_ref().ok().and_then(|taken| taken.as_ref().map(|taken| taken.kept.clone()));
        if let Some(kept) = kept {
            let _ = std::fs::remove_file(kept);
        }
        taken?;
        disk::rename(&file, &made).map_err(trouble)?;
    }
    // The people the log has forgotten are said by the copy's root, with those the copy had.
    if let Some(Value::Rec(root)) = read_root(&made) {
        if let Some(Value::List(people)) = root.get("forgotten") {
            forgotten.extend(people.iter().filter_map(|person| match person {
                Value::Text(hex) => Some(hex.to_string()),
                _ => None,
            }));
        }
        let mut fields: Vec<_> = root.fields().into_iter().filter(|(name, _)| &**name != "forgotten").collect();
        let people = forgotten.iter().map(|hex| Value::text(hex.as_str())).collect();
        fields.push(("forgotten".into(), Value::List(people)));
        write_root(&made, &Value::Rec(Rec::sorted(fields))).map_err(trouble)?;
    }
    drop(own_keys);
    take_place(log, &made).map_err(own)
}

/// Where a store that is to take the place of a log's is made, beside it.
pub(crate) fn beside(log: &Path) -> PathBuf {
    with_suffix(log, ".restoring")
}

/// A store made whole beside a log this process holds, in the place of the log's: at one step it is the log, and what is
/// left to move is finished now, or by the next that writes to the log.
///
/// # Errors
/// When the disk refuses: before the step the log is as it was, and after it the store is the log.
pub(crate) fn take_place(log: &Path, made: &Path) -> io::Result<()> {
    if !made.join("archive").exists() {
        disk::write_file(&made.join(NO_ARCHIVE), &[])?;
    }
    sync_dir(made)?;
    disk::rename(made, &log.join(RESTORED))?;
    sync_dir(log)?;
    finish(log)
}
