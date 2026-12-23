//! A log the first build wrote, taken over into a store
//! ([design](../../../../docs/design/storage.md#the-store-of-the-rust-build)): its frames written to a new store
//! beside it, with its checkpoints and its keys, which is then renamed into its place. The old log is kept beside it,
//! without its keys, which are now in the store, so a forget clears a person from the old log too.

use super::keyfile::KeyFile;
use super::keys::{Keys, lock_value, person_of, subject_of};
use super::old::{Form, read_old};
use super::store::{Checkpoint, Store};
use crate::world::serve::token_key;
use skelpy_core::log::event::STORE_FORMAT;
use skelpy_core::log::frame::{Damage, Found, frame_kind, framed, legacy_frames, read_value_frame, scan_frames};
use skelpy_core::value::{Rec, Value, hex};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What taking a log over did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakenOver {
    /// Where the old log was kept, beside the store.
    pub kept: PathBuf,
    /// The frames written to the store, the root first.
    pub frames: usize,
    /// The events a crash had cut from the end of the old log, which no commit had answered.
    pub lost: usize,
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

// The value of a checkpoint's frame, summed with no salt.
fn checkpoint_value(bytes: &[u8]) -> Option<Value> {
    match read_value_frame(bytes, 0, None) {
        Found::Frame(value, end) if end == bytes.len() => Some(value),
        _ => None,
    }
}

pub(crate) fn key_bytes(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut key = [0u8; 32];
    for (at, byte) in key.iter_mut().enumerate() {
        *byte = u8::from_str_radix(hex.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    Some(key)
}

/// The log at a path taken over, when it is a log the first build wrote; none when it is a store already, or there is
/// none.
///
/// # Errors
/// When the old log is damaged, or the disk refuses. The old log is then where it was, as it was.
pub fn take_over(path: &Path) -> Result<Option<TakenOver>, String> {
    if !path.is_file() {
        finish(path)?;
        return Ok(None);
    }
    taking(path, None)
}

/// A copy in the first build's form, at a path beside a log it is put back in place of, taken over with the keys of
/// that log: a person's value the copy holds as it is, of a format before today's, is sealed with the key the log holds
/// for them, made when it holds none, and cleared for a person the log has forgotten since the copy was made, so a copy
/// put back gives back nothing a `forget` cleared. The keys it made are in the store it makes.
///
/// # Errors
/// As `take_over`.
pub fn take_over_copy(path: &Path, keys: &Keys, forgotten: &[String]) -> Result<Option<TakenOver>, String> {
    if !path.is_file() {
        return Ok(None);
    }
    taking(path, Some((keys, forgotten)))
}

// A log taken over, with its own keys, or with those of the log a copy is put back in place of.
fn taking(path: &Path, given: Option<(&Keys, &[String])>) -> Result<Option<TakenOver>, String> {
    let shown = path.display().to_string();
    let old = read_old(path)?;
    let scanned = if framed(&old.bytes) { scan_frames(&old.bytes) } else { Ok(legacy_frames(&old.bytes)) };
    let scanned = scanned.map_err(|Damage(why)| format!("{shown}: {why}"))?;
    let kept = with_suffix(path, if old.form == Form::Sqlite { ".sqlite" } else { ".file" });
    let Some(root) = scanned.values.first() else {
        // A log nothing was written to holds nothing to take over: it is put aside, and a store is made in its place.
        crate::disk::rename(path, &kept).map_err(|err| format!("{shown}: {err}"))?;
        return Ok(Some(TakenOver { kept, frames: 0, lost: scanned.lost }));
    };
    // Each key seals every event of the store it is made with, of which it is the only one of its person.
    // The keys: those beside the log, or, for a copy, those of the log it is put back in place of; then those a log of
    // format 3 kept in itself; and none of a person whose forget the log holds, as when the process stopped between
    // the log and the keys.
    let mut keys = old.keys;
    if let Some((given, _)) = given {
        keys = Keys::new();
        for subject in given.subjects() {
            keys.adopt(subject, given.get(subject).unwrap_or_default(), 0);
        }
    }
    if let Some(Value::Rec(held)) = root.field("keys") {
        for (subject, key) in held.iter() {
            if let Value::Text(key) = key {
                keys.adopt(subject, key, 0);
            }
        }
    }
    let mut last_seq = match root.field("seq") {
        Some(Value::Int(seq)) => *seq,
        _ => 0,
    };
    for value in &scanned.values[1..] {
        match (frame_kind(value), value.field("seq")) {
            ("key", _) => {
                if let (Some(Value::Text(subject)), Some(Value::Text(key))) =
                    (value.field("subject"), value.field("key"))
                {
                    keys.adopt(subject, key, 0);
                }
            }
            ("", Some(Value::Int(seq))) => last_seq = last_seq.max(*seq),
            _ => {}
        }
    }
    // The people forgotten: those the root says, and those of a forget the log holds whose keys were not deleted.
    let mut forgotten: Vec<&str> =
        old.forgets.iter().filter(|(_, seq)| *seq <= last_seq).map(|(subject, _)| subject.as_str()).collect();
    if let Some(people) = root.field("forgotten") {
        forgotten.extend(people.items().iter().filter_map(|person| match person {
            Value::Text(hex) => Some(&**hex),
            _ => None,
        }));
    }
    if let Some((_, since)) = given {
        forgotten.extend(since.iter().map(String::as_str));
    }
    let gone = |subject: &str| forgotten.contains(&person_of(subject));
    let new = with_suffix(path, ".new");
    if new.exists() {
        // What a taking over that stopped half way left: the old log is still where it was, and is read again.
        crate::disk::remove_all(&new).map_err(|err| format!("{}: {err}", new.display()))?;
    }
    let today = today(root, &scanned.values[1..], &mut keys, &gone);
    let written = write_store(&new, &today, &old.checkpoints, &keys, &gone);
    if let Err(why) = written {
        let _ = crate::disk::remove_all(&new);
        return Err(why);
    }
    // The old log is put aside, and the store takes its place; the old keys, now in the store, are deleted. A process
    // that stops between the two is finished by the next that opens the log.
    let moved =
        |from: &Path, to: &Path| crate::disk::rename(from, to).map_err(|err| format!("{}: {err}", from.display()));
    moved(path, &kept)?;
    let wal = with_suffix(path, "-wal");
    if wal.exists() {
        moved(&wal, &with_suffix(&kept, "-wal"))?;
    }
    let _ = std::fs::remove_file(with_suffix(path, "-shm"));
    sync_beside(path)?;
    finish(path)?;
    Ok(Some(TakenOver { kept, frames: today.frames.len() + 1, lost: scanned.lost }))
}

// The store a log is taken over into, written whole beside it: its root and frames, its checkpoints, and its keys.
fn write_store(
    new: &Path,
    today: &Today,
    checkpoints: &[super::old::Checkpoint],
    keys: &Keys,
    gone: &impl Fn(&str) -> bool,
) -> Result<(), String> {
    let trouble = |err: super::store::Trouble| format!("{}: {err}", new.display());
    let mut store = Store::create(new, &today.root).map_err(trouble)?;
    for chunk in today.frames.chunks(1024) {
        store.append(chunk).map_err(trouble)?;
    }
    store.sync().map_err(trouble)?;
    let frames = today.frames.len() as u64;
    // A checkpoint of a log of an earlier format holds its values as they were, and is of frames written again.
    let checkpoints = if today.again { &[] } else { checkpoints };
    for checkpoint in checkpoints {
        let (Ok(n), Ok(seq)) = (usize::try_from(checkpoint.n), u64::try_from(checkpoint.seq)) else { continue };
        // A checkpoint is of the frames the store holds up to the one it was of in the old log, which held the people
        // who came as frames too; one that does not read, or is of frames the log does not hold, is passed over.
        let n = if n == 0 { Some(0) } else { today.kept.get(n - 1).copied() };
        if let (Some(n), Some(value)) = (n.filter(|n| *n <= frames), checkpoint_value(&checkpoint.frame)) {
            store.checkpoint(&Checkpoint { n, seq, value }).map_err(trouble)?;
        }
    }
    let io = |err: std::io::Error| format!("{}: {err}", new.display());
    let mut file = KeyFile::open(&new.join("keys")).map_err(io)?;
    for subject in keys.subjects() {
        if let Some(key) = keys.get(subject).and_then(key_bytes).filter(|_| !gone(subject)) {
            file.insert(subject, &key, keys.from(subject)).map_err(io)?;
        }
    }
    file.sync().map_err(io)
}

// What a taking over leaves to do once the old log is put aside: the new store renamed into its place, made durable,
// and the old keys, now in the store, deleted, so a forget clears a person from them too. Each is done again by the
// next process that opens the log when the one before stopped before it.
fn finish(path: &Path) -> Result<(), String> {
    let set_aside = [".file", ".sqlite"].iter().any(|suffix| with_suffix(path, suffix).is_file());
    if !set_aside {
        return Ok(());
    }
    let new = with_suffix(path, ".new");
    if !path.exists() && new.is_dir() {
        crate::disk::rename(&new, path).map_err(|err| format!("{}: {err}", new.display()))?;
        sync_beside(path)?;
    }
    let old_keys = with_suffix(path, ".keys");
    if path.is_dir() && old_keys.is_file() {
        crate::disk::remove(&old_keys).map_err(|err| format!("{}: {err}", old_keys.display()))?;
        sync_beside(path)?;
    }
    Ok(())
}

// The folder a log is in, its new names made durable.
fn sync_beside(path: &Path) -> Result<(), String> {
    let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty()).unwrap_or(Path::new("."));
    crate::disk::sync_dir(folder).map_err(|err| format!("{}: {err}", folder.display()))
}

// A log as today's format writes it, from one the first build wrote.
struct Today {
    root: Value,
    frames: Vec<Value>,
    // For each frame of the old log after its root, how many of its frames up to it the store holds.
    kept: Vec<u64>,
    // Whether its frames were written again, as those of a log of an earlier format are.
    again: bool,
}

// The root and the frames of an old log as the store keeps them. The people who came after it was last written whole
// are in its root, each device by the hash of its token, as a log from before tokens were hashed did not keep it, and
// the identity it is to hand out next is past theirs. A log of a format before today's is written again in today's, as
// the first build did once it had read one: with a salt of its own, without the keys a log of format 3 kept in itself,
// and each person's value sealed with their key, so a copy of the store taken after holds none of them as they are.
fn today(root: &Value, frames: &[Value], keys: &mut Keys, gone: &impl Fn(&str) -> bool) -> Today {
    let format = match root.field("format") {
        Some(Value::Int(format)) => *format,
        _ => 1,
    };
    let again = format < STORE_FORMAT;
    let mut accounts: Vec<(Arc<str>, Value)> = match root.field("accounts") {
        Some(Value::Rec(accounts)) => {
            accounts.iter().map(|(token, id)| (Arc::from(hashed(token)), id.clone())).collect()
        }
        _ => Vec::new(),
    };
    let mut next = match root.field("next") {
        Some(Value::Int(next)) => *next,
        _ => 0,
    };
    // A log given whole in one value holds its events in its root.
    let embedded = root.field("events").map(|events| events.items().to_vec()).unwrap_or_default();
    let frames = if frames.is_empty() { embedded } else { frames.to_vec() };
    let mut kept = Vec::with_capacity(frames.len());
    let mut counted = Vec::with_capacity(frames.len());
    for frame in frames {
        match frame_kind(&frame) {
            "account" => {
                if let (Some(Value::Text(token)), Some(id)) = (frame.field("token"), frame.field("id")) {
                    let token: Arc<str> = Arc::from(hashed(token));
                    accounts.retain(|(held, _)| *held != token);
                    accounts.push((token, id.clone()));
                }
                if let Some(Value::Int(after)) = frame.field("next") {
                    next = next.max(*after);
                }
            }
            "key" => {}
            _ if again => kept.push(lock_value(&cleared(frame, gone), keys, 0)),
            _ => kept.push(frame),
        }
        counted.push(kept.len() as u64);
    }
    // The root as it was, but for what today's format says of it; the events of a log on disk are in its frames.
    let mut set = vec![
        ("accounts", Value::Rec(Rec::sorted(accounts))),
        ("next", Value::Int(next)),
        ("events", Value::List(Vec::new().into())),
    ];
    if again {
        set.extend([("format", Value::Int(STORE_FORMAT)), ("salt", Value::text(hex(&salt())))]);
    }
    let old = match root {
        Value::Rec(rec) => rec.fields(),
        _ => Vec::new(),
    };
    let changed: Vec<&str> = set.iter().map(|(name, _)| *name).collect();
    let fields: Vec<(Arc<str>, Value)> = old
        .into_iter()
        .filter(|(name, _)| &**name != "keys" && !changed.contains(&&**name))
        .chain(set.into_iter().map(|(name, value)| (Arc::from(name), value)))
        .collect();
    Today { root: Value::Rec(Rec::sorted(fields)), frames: kept, kept: counted, again }
}

// What the log keeps of a device's token: its hash, which a token of 32 characters, from before they were hashed, is
// made into.
fn hashed(token: &str) -> String {
    if token.len() == 64 { token.to_string() } else { token_key(token) }
}

// A value with each value of a person whose forget the log holds cleared, which is not sealed with a key made anew.
fn cleared(value: Value, gone: &impl Fn(&str) -> bool) -> Value {
    match value {
        Value::Personal(ref personal)
            if subject_of(&personal.subject, personal.until).is_some_and(|subject| gone(&subject)) =>
        {
            Value::Forgotten
        }
        Value::List(_) | Value::Rec(_) | Value::Some(_) | Value::Personal(_) => {
            value.map_children(&mut |child| cleared(child, gone))
        }
        other => other,
    }
}

// A new salt, from the system's randomness.
fn salt() -> [u8; 16] {
    let mut salt = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut salt).expect("the system's randomness");
    salt
}
