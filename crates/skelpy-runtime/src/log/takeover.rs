//! A log the first build wrote, taken over into a store
//! ([design](../../../../docs/design/storage.md#the-store-of-the-rust-build)): its frames written to a new store
//! beside it, with its checkpoints and its keys, which is then renamed into its place. The old log is kept beside it,
//! without its keys, which are now in the store, so a forget clears a person from the old log too.

use super::keyfile::KeyFile;
use super::old::{Form, read_old};
use super::store::{Checkpoint, Store};
use skelpy_core::log::frame::{Damage, crc32, frame_kind, framed, legacy_frames, scan_frames};
use skelpy_core::value::Value;
use skelpy_core::value::codec::decode;
use std::path::{Path, PathBuf};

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
    let length = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let sum = u32::from_le_bytes(bytes.get(4 + length..8 + length)?.try_into().ok()?);
    (crc32(&bytes[..4 + length], None) == sum).then(|| decode(&bytes[4..4 + length]).ok()).flatten()
}

fn key_bytes(hex: &str) -> Option<[u8; 32]> {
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
        for (subject, key) in &held.fields {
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
    let forgotten: Vec<&str> =
        old.forgets.iter().filter(|(_, seq)| *seq <= last_seq).map(|(subject, _)| subject.as_str()).collect();
    let gone = |subject: &str| {
        let person = subject.split('@').next().unwrap_or(subject);
        forgotten.contains(&person)
    };
    let new = with_suffix(path, ".new");
    if new.exists() {
        // What a taking over that stopped half way left: the old log is still where it was, and is read again.
        std::fs::remove_dir_all(&new).map_err(|err| format!("{}: {err}", new.display()))?;
    }
    let written = (|| -> Result<(), String> {
        let trouble = |err: super::store::Trouble| format!("{}: {err}", new.display());
        let mut store = Store::create(&new, root).map_err(trouble)?;
        for chunk in scanned.values[1..].chunks(1024) {
            store.append(chunk).map_err(trouble)?;
        }
        store.sync().map_err(trouble)?;
        let frames = scanned.values.len() as u64 - 1;
        for checkpoint in &old.checkpoints {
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
    Ok(Some(TakenOver { kept, frames: scanned.values.len(), lost: scanned.lost }))
}
