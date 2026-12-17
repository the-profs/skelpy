//! A log the first build wrote, taken over into a store
//! ([design](../../../../docs/design/storage.md#the-store-of-the-rust-build)): its frames written to a new store
//! beside it, with its checkpoints and its keys, which is then renamed into its place. The old log is kept beside it,
//! without its keys, which are now in the store, so a forget clears a person from the old log too.

use super::keyfile::KeyFile;
use super::keys::{Keys, lock_value};
use super::old::{Form, read_old};
use super::store::{Checkpoint, Store};
use crate::world::serve::token_key;
use skelpy_core::log::event::LOG_FORMAT;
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
        return Ok(None);
    }
    let shown = path.display().to_string();
    let old = read_old(path)?;
    let scanned = if framed(&old.bytes) { scan_frames(&old.bytes) } else { Ok(legacy_frames(&old.bytes)) };
    let scanned = scanned.map_err(|Damage(why)| format!("{shown}: {why}"))?;
    let kept = with_suffix(path, if old.form == Form::Sqlite { ".sqlite" } else { ".file" });
    let Some(root) = scanned.values.first() else {
        // A log nothing was written to holds nothing to take over: it is put aside, and a store is made in its place.
        std::fs::rename(path, &kept).map_err(|err| format!("{shown}: {err}"))?;
        return Ok(Some(TakenOver { kept, frames: 0, lost: scanned.lost }));
    };
    // The keys: those beside the log, those a log of format 3 kept in itself, and none of a person whose forget the
    // log holds, as when the process stopped between the log and the keys.
    let mut keys = old.keys;
    if let Some(Value::Rec(held)) = root.field("keys") {
        for (subject, key) in held.iter() {
            if let Value::Text(key) = key {
                keys.adopt(subject, key);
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
                    keys.adopt(subject, key);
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
    let gone = |subject: &str| {
        let person = subject.split('@').next().unwrap_or(subject);
        forgotten.contains(&person)
    };
    let new = with_suffix(path, ".new");
    if new.exists() {
        // What a taking over that stopped half way left: the old log is still where it was, and is read again.
        std::fs::remove_dir_all(&new).map_err(|err| format!("{}: {err}", new.display()))?;
    }
    let today = today(root, &scanned.values[1..], &mut keys, &gone);
    let written = (|| -> Result<(), String> {
        let trouble = |err: super::store::Trouble| format!("{}: {err}", new.display());
        let mut store = Store::create(&new, &today.root).map_err(trouble)?;
        for chunk in today.frames.chunks(1024) {
            store.append(chunk).map_err(trouble)?;
        }
        store.sync().map_err(trouble)?;
        let frames = today.frames.len() as u64;
        // A checkpoint of a log of an earlier format holds its values as they were, and is of frames written again.
        let checkpoints: &[super::old::Checkpoint] = if today.again { &[] } else { &old.checkpoints };
        for checkpoint in checkpoints {
            let (Ok(n), Ok(seq)) = (u64::try_from(checkpoint.n), u64::try_from(checkpoint.seq)) else { continue };
            // A checkpoint that does not read, or is of frames the log does not hold, is passed over.
            if let Some(value) = checkpoint_value(&checkpoint.frame).filter(|_| n <= frames) {
                store.checkpoint(&Checkpoint { n, seq, value }).map_err(trouble)?;
            }
        }
        let mut file = KeyFile::open(&new.join("keys")).map_err(|err| format!("{}: {err}", new.display()))?;
        for subject in keys.subjects() {
            if gone(subject) {
                continue;
            }
            if let Some(key) = keys.get(subject).and_then(key_bytes) {
                file.insert(subject, &key).map_err(|err| format!("{}: {err}", new.display()))?;
            }
        }
        file.sync().map_err(|err| format!("{}: {err}", new.display()))?;
        Ok(())
    })();
    if let Err(why) = written {
        let _ = std::fs::remove_dir_all(&new);
        return Err(why);
    }
    // The old log is put aside, and the store takes its place; the old keys, now in the store, are deleted.
    let moved = |from: &Path, to: &Path| std::fs::rename(from, to).map_err(|err| format!("{}: {err}", from.display()));
    moved(path, &kept)?;
    let wal = with_suffix(path, "-wal");
    if wal.exists() {
        moved(&wal, &with_suffix(&kept, "-wal"))?;
    }
    let _ = std::fs::remove_file(with_suffix(path, "-shm"));
    moved(&new, path)?;
    let old_keys = with_suffix(path, ".keys");
    if old_keys.exists() {
        std::fs::remove_file(&old_keys).map_err(|err| format!("{}: {err}", old_keys.display()))?;
    }
    Ok(Some(TakenOver { kept, frames: today.frames.len() + 1, lost: scanned.lost }))
}

// A log as today's format writes it, from one the first build wrote.
struct Today {
    root: Value,
    frames: Vec<Value>,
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
    let again = format < LOG_FORMAT;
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
            _ if again => kept.push(lock_value(&cleared(frame, gone), keys)),
            _ => kept.push(frame),
        }
    }
    // The root as it was, but for what today's format says of it; the events of a log on disk are in its frames.
    let mut set = vec![
        ("accounts", Value::Rec(Rec::sorted(accounts))),
        ("next", Value::Int(next)),
        ("events", Value::List(Vec::new().into())),
    ];
    if again {
        set.extend([("format", Value::Int(LOG_FORMAT)), ("salt", Value::text(hex(&salt())))]);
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
    Today { root: Value::Rec(Rec::sorted(fields)), frames: kept, again }
}

// What the log keeps of a device's token: its hash, which a token of 32 characters, from before they were hashed, is
// made into.
fn hashed(token: &str) -> String {
    if token.len() == 64 { token.to_string() } else { token_key(token) }
}

// A value with each value of a person whose forget the log holds cleared, which is not sealed with a key made anew.
fn cleared(value: Value, gone: &impl Fn(&str) -> bool) -> Value {
    match value {
        Value::Personal(ref personal) if matches!(personal.subject, Value::Id(_)) && gone(&personal.subject.key()) => {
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
