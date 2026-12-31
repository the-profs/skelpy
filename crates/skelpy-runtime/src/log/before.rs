//! The log as it was before a changed program wrote in it. A program that says other records or other kinds than the one
//! that wrote the log before writes what that one does not read, so before its first event the log is kept as it is, in
//! the folder `before` of its own: `skelpy restore` puts it back, for the version of the program before
//! (docs/spec/log.md#the-log-before-a-change).

use crate::disk;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

// How long it is kept: a version that ran so long is not gone back from, and what the log lets go of meanwhile goes.
const KEPT: Duration = Duration::from_hours(30 * 24);

/// Where a log keeps what it was.
#[must_use]
pub fn before_of(log: &Path) -> PathBuf {
    log.join("before")
}

/// The log kept as it is now, by the process that writes it, in place of what was kept before. A file that is never
/// written again where it is, as every one is but the last segment and what the archive adds to, is given a second name,
/// so a large log costs what its last segment does: the frames of it, which take `written` bytes of its file, and
/// not the room made ahead of them, nor that of the next segment.
///
/// # Errors
/// When the disk refuses: what was kept before is as it was, or gone.
pub fn keep(log: &Path, written: u64) -> io::Result<()> {
    let (kept, made) = (before_of(log), log.join("before.tmp"));
    disk::remove_all(&made)?;
    disk::make_dir(&made)?;
    second(&log.join("root"), &made.join("root"))?;
    for part in ["segments", "checkpoints", "archive"] {
        let from = log.join(part);
        if !from.is_dir() {
            continue;
        }
        let to = made.join(part);
        disk::make_dir(&to)?;
        let mut files: Vec<PathBuf> =
            std::fs::read_dir(&from)?.map(|entry| entry.map(|entry| entry.path())).collect::<io::Result<_>>()?;
        files.sort_unstable();
        let last = files.iter().rfind(|file| file.extension() == Some(OsStr::new("seg"))).cloned();
        // A file being written under the name it is made by is no part of a log, and may have its own name by the
        // time it is read.
        let made = |file: &&PathBuf| file.extension() != Some(OsStr::new("tmp"));
        for file in files.iter().filter(|file| file.is_file()).filter(made) {
            let Some(name) = file.file_name() else { continue };
            let numbered = name.to_str().is_some_and(|name| name.starts_with(|first: char| first.is_ascii_digit()));
            if part == "segments" && Some(file) == last.as_ref() {
                let held = std::fs::read(file)?;
                let frames = usize::try_from(written).map_or(held.len(), |written| written.min(held.len()));
                disk::write_file(&to.join(name), &held[..frames])?;
            } else if name == "chain" || name == "kept" {
                disk::write_file(&to.join(name), &std::fs::read(file)?)?;
            } else if part != "segments" || numbered {
                second(file, &to.join(name))?;
            }
        }
        disk::sync_dir(&to)?;
    }
    disk::sync_dir(&made)?;
    disk::remove_all(&kept)?;
    disk::rename(&made, &kept)?;
    disk::sync_dir(log)
}

// A file under a second name, or, where the system gives none, a copy of it.
fn second(file: &Path, to: &Path) -> io::Result<()> {
    if disk::link(file, to).is_ok() {
        return Ok(());
    }
    disk::write_file(to, &std::fs::read(file)?)
}

/// What a log kept of itself let go of, once it is old.
///
/// # Errors
/// When the disk refuses.
pub fn let_go(log: &Path) -> io::Result<()> {
    let kept = before_of(log);
    let Ok(made) = std::fs::metadata(&kept).and_then(|kept| kept.modified()) else { return Ok(()) };
    if SystemTime::now().duration_since(made).is_ok_and(|age| age > KEPT) {
        disk::remove_all(&kept)?;
    }
    Ok(())
}
