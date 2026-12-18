//! A copy put back in place of a log (docs/spec/log.md, "A copy"), while nothing holds the log: a copy of a store, or a
//! log the first build wrote, which is taken over as it is put back. The keys of the people stay the log's own: a copy
//! holds none, and a person forgotten since the copy was made stays forgotten.

use super::keyfile::KeyFile;
use super::lock::{Held, Lock, holder};
use super::store::copy_dir;
use super::store::read_root;
use super::takeover::{key_bytes, take_over, take_over_copy};
use std::path::{Path, PathBuf};

// The parts of a store a copy replaces: what it holds, and not its keys, its lock, or who holds it. A copy without an
// archive leaves the log without one.
const PARTS: [&str; 4] = ["root", "segments", "checkpoints", "archive"];

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// A copy put back in place of the log at a path. A log the first build wrote is taken over first, so its people's
/// keys are in the store; a copy in the first build's form is taken over beside it.
///
/// # Errors
/// When a process holds the log, the copy is not there, or the disk refuses; the log is then as it was, but when the
/// disk refused while the parts were swapped, which leaves the log's own beside them, ending `.old`.
pub fn restore(log: &Path, copy: &Path) -> Result<(), String> {
    let shown = log.display();
    if let Some(held) = holder(log) {
        return Err(format!("{shown} is open in process {}; stop it first", held.pid));
    }
    if !copy.exists() {
        return Err(format!("no file {}", copy.display()));
    }
    take_over(log)?;
    if !log.exists() {
        std::fs::create_dir_all(log).map_err(|err| format!("{shown}: {err}"))?;
    }
    let _lock = Lock::take(log).map_err(|held| match held {
        Held::By(_) => format!("{shown} is open in another process; stop it first"),
        Held::Io(err) => format!("{shown}: {err}"),
    })?;
    let mut own_keys = KeyFile::open(&log.join("keys")).map_err(|err| format!("{shown}: {err}"))?;
    // The copy, as a store, beside the log.
    let made = with_suffix(log, ".restoring");
    let trouble = |err: std::io::Error| format!("{}: {err}", made.display());
    if made.exists() {
        std::fs::remove_dir_all(&made).map_err(trouble)?;
    }
    if copy.is_dir() {
        copy_dir(copy, &made).map_err(|err| format!("{}: {err}", made.display()))?;
    } else {
        let file = with_suffix(log, ".restoring.file");
        std::fs::copy(copy, &file).map_err(|err| format!("{}: {err}", file.display()))?;
        // A copy of a format before today's is sealed with the log's keys, and a person the log has forgotten since
        // stays forgotten.
        let forgotten: Vec<String> = read_root(log)
            .and_then(|root| root.field("forgotten").map(|people| people.items().to_vec()))
            .unwrap_or_default()
            .iter()
            .filter_map(|person| match person {
                skelpy_core::value::Value::Text(hex) => Some(hex.to_string()),
                _ => None,
            })
            .collect();
        let taken = take_over_copy(&file, own_keys.keys(), &forgotten);
        let kept = taken.as_ref().ok().and_then(|taken| taken.as_ref().map(|taken| taken.kept.clone()));
        if let Some(kept) = kept {
            let _ = std::fs::remove_file(kept);
        }
        taken?;
        std::fs::rename(&file, &made).map_err(trouble)?;
    }
    // The keys a copy of a format before today's was sealed with that the log did not hold, kept before the copy is.
    let made_keys = made.join("keys");
    if made_keys.is_file() {
        let copied = KeyFile::open(&made_keys).map_err(|err| format!("{}: {err}", made_keys.display()))?;
        let mut added = false;
        for subject in copied.keys().subjects() {
            if own_keys.keys().get(subject).is_none()
                && let Some(key) = copied.keys().get(subject).and_then(key_bytes)
            {
                own_keys.insert(subject, &key).map_err(|err| format!("{shown}: {err}"))?;
                added = true;
            }
        }
        if added {
            own_keys.sync().map_err(|err| format!("{shown}: {err}"))?;
        }
    }
    // The parts of the log swapped for the copy's, its own kept aside until the copy's are in place. What a restore that
    // stopped left aside is the log's old parts, which the log's own replaced: gone first, so a folder is renamed into
    // a place that is free, as every system asks.
    let swap = |from: &Path, to: &Path| std::fs::rename(from, to).map_err(|err| format!("{}: {err}", from.display()));
    for part in PARTS {
        let old = with_suffix(&log.join(part), ".old");
        let cleared = if old.is_dir() { std::fs::remove_dir_all(&old) } else { std::fs::remove_file(&old) };
        if let Err(err) = cleared
            && err.kind() != std::io::ErrorKind::NotFound
        {
            return Err(format!("{}: {err}", old.display()));
        }
    }
    for part in PARTS {
        let own = log.join(part);
        if own.exists() {
            swap(&own, &with_suffix(&own, ".old"))?;
        }
    }
    for part in PARTS {
        if made.join(part).exists() {
            swap(&made.join(part), &log.join(part))?;
        }
    }
    for part in PARTS {
        let old = with_suffix(&log.join(part), ".old");
        let _ = if old.is_dir() { std::fs::remove_dir_all(&old) } else { std::fs::remove_file(&old) };
    }
    let _ = std::fs::remove_dir_all(&made);
    Ok(())
}
