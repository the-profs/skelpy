//! A copy put back in place of a log (docs/spec/log.md, "A copy put back"), while nothing holds the log: a copy of a
//! store, or a log the first build wrote, which is taken over as it is put back. The keys of the people stay the log's
//! own: a copy holds none, and a person forgotten since the copy was made stays forgotten.
//!
//! The copy is made whole beside the log and then moved into it at one step, as its folder `restored`: before that step
//! the log is as it was, and after it the copy is the log, whose parts this process, or the next that writes to the log,
//! moves to their places. The parts they take the place of are kept in a folder beside the log, which is a copy of the
//! log as it was, unless the copy put back holds every event of it.

use super::keyfile::{Held as Kept, KeyFile, read_forgets, write_forgets};
use super::lock::{Held, Lock, holder};
use super::store::{Reading, Store, copy_dir, read_root, write_root};
use super::takeover::{key_bytes, take_over, take_over_copy};
use crate::disk::{self, sync_dir};
use skelpy_core::log::event::{set_field, texts_of};
use skelpy_core::value::Value;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

/// The folder of a log a copy waits in to take the place of its parts, once it is whole and on the disk.
pub(super) const RESTORED: &str = "restored";

// The parts of a store a copy replaces: what it holds, and not its keys, its lock, or who holds it.
const PARTS: [&str; 4] = ["segments", "checkpoints", "archive", "root"];

// A file of `restored` that says the copy has no archive, so the log's own goes.
const NO_ARCHIVE: &str = "no-archive";

// A file of `restored` that names the folder beside the log the log's own parts are kept in.
const ASIDE: &str = "aside";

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
    let aside = match std::fs::read_to_string(from.join(ASIDE)) {
        Ok(name) => Some(log.with_file_name(name)),
        Err(err) if err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    if let Some(aside) = &aside {
        disk::make_dir(aside)?;
    }
    // One of the log's own parts gives up its place: kept aside, or taken away.
    let clear = |part: &str| match &aside {
        Some(aside) if log.join(part).exists() => {
            disk::rename(&log.join(part), &aside.join(part))?;
            sync_dir(aside)
        }
        _ => disk::remove_all(&log.join(part)).map(|_| ()),
    };
    if from.join(NO_ARCHIVE).is_file() {
        clear("archive")?;
        disk::remove(&from.join(NO_ARCHIVE))?;
    }
    // The keys a copy of a format before today's was sealed with, as it was taken over, of all its events.
    let copied = from.join("keys");
    if copied.is_file() {
        let held = Kept::read(&copied)?;
        let mut keys = KeyFile::open(&log.join("keys"))?;
        for (salt, first) in held.logs() {
            keys.is_of(salt, first)?;
        }
        for subject in held.keys().subjects() {
            if let Some(key) = held.keys().get(subject).and_then(key_bytes) {
                keys.insert(subject, &key, held.keys().from(subject))?;
            }
        }
        keys.sync()?;
        disk::remove(&copied)?;
    }
    for part in PARTS {
        if from.join(part).exists() {
            clear(part)?;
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
// a stop left; the keys the file still holds of any of them are deleted now. Of a log that no longer opens, a forget
// begun is taken as one it holds.
fn forgotten_of(log: &Path, keys: &mut KeyFile) -> io::Result<BTreeSet<String>> {
    let mut forgotten: BTreeSet<String> = BTreeSet::new();
    if let Some(root) = read_root(log) {
        super::lost::old_deleted(keys, &root)?;
        forgotten.extend(texts_of(root.field("forgotten")));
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

/// A log, or a copy of one, that a copy took the place of, kept as it was, without its keys: a copy, which can be put
/// back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Replaced {
    /// The folder it is in, beside its place.
    pub path: PathBuf,
    /// The number of its last event; none when it does not read.
    pub last: Option<i64>,
}

/// Where the log at a path is kept when the copy that is to take its place does not hold every event of it, or it does
/// not read: a copy that lacks nothing of it takes its place, and nothing is kept.
pub(crate) fn replaced(log: &Path, made: &Path) -> Option<Replaced> {
    let own = read_root(log);
    if own.is_none() && !log.join("segments").exists() {
        return None;
    }
    let opened = |dir: &Path| Store::open(dir, Reading::Peek).ok().map(|(store, opened)| (store, opened.last_seq()));
    let held = opened(log);
    if let (Some(own), Some((store, last))) = (&own, &held) {
        let salt = |root: &Value| root.field("salt").cloned();
        let event = |store: &Store| u64::try_from(*last).ok().and_then(|seq| store.event(seq).ok().flatten());
        let whole = || {
            let (copied, up_to) = opened(made)?;
            Some(
                up_to >= *last
                    && read_root(made).and_then(|root| salt(&root)) == salt(own)
                    && event(&copied) == event(store),
            )
        };
        if *last == 0 || whole() == Some(true) {
            return None;
        }
    }
    let (mut path, mut n) = (with_suffix(log, ".replaced"), 1);
    while path.exists() {
        n += 1;
        path = with_suffix(log, &format!(".replaced-{n}"));
    }
    Some(Replaced { path, last: held.map(|(_, last)| last) })
}

/// A copy put back in place of the log at a path. A log the first build wrote is taken over first, so its people's
/// keys are in the store; a copy in the first build's form is taken over beside it. The log it takes the place of is
/// kept beside it, unless the copy holds every event of it.
///
/// # Errors
/// When a process holds the log, the copy is not there, or the disk refuses: the log is then as it was, or, once the
/// copy is whole in its folder, the copy's, which the next that writes to it finishes.
pub fn restore(log: &Path, copy: &Path) -> Result<Option<Replaced>, String> {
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
    if let Some(root) = read_root(&made) {
        forgotten.extend(texts_of(root.field("forgotten")));
        let people = forgotten.iter().map(|hex| Value::text(hex.as_str())).collect();
        write_root(&made, &set_field(&root, "forgotten", Value::List(people))).map_err(trouble)?;
    }
    drop(own_keys);
    let replaced = replaced(log, &made);
    if let Some(name) = replaced.as_ref().and_then(|replaced| replaced.path.file_name()) {
        disk::write_file(&made.join(ASIDE), name.to_string_lossy().as_bytes()).map_err(trouble)?;
    }
    take_place(log, &made).map_err(own)?;
    Ok(replaced)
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
