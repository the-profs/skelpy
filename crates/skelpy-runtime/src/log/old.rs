//! A log the first build wrote, read: a database of SQLite, with its write-ahead log when it has one, or the file of
//! 0.3 or of a build before it, given as the bytes the journal reads, the file's form, whichever it was kept in; the
//! checkpoints of SQLite; and the keys beside it.

use super::keys::Keys;
use skelpy_core::log::frame::MAGIC;
use skelpy_core::log::sqlite::{Column, Database, MAGIC as SQLITE};
use std::path::Path;

/// The form a log was kept in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    /// A database of SQLite.
    Sqlite,
    /// The file.
    File,
}

/// A checkpoint of a log in SQLite: the last frame and the last event it is of, and its frame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    /// The last frame it is of.
    pub n: i64,
    /// The last event.
    pub seq: i64,
    /// Its frame, summed with no salt.
    pub frame: Vec<u8>,
}

/// A log the first build wrote.
pub struct OldLog {
    /// The form it was kept in.
    pub form: Form,
    /// Its bytes as the journal reads them: of the file as they are, of SQLite as the file's form.
    pub bytes: Vec<u8>,
    /// Its checkpoints, in their order.
    pub checkpoints: Vec<Checkpoint>,
    /// The keys beside it.
    pub keys: Keys,
    /// The forgets begun and not ended, each subject with the event it was to be.
    pub forgets: Vec<(String, i64)>,
}

/// The log at a path, with what is beside it.
///
/// # Errors
/// When a file does not read, or a database is not a log.
pub fn read_old(path: &Path) -> Result<OldLog, String> {
    let shown = path.display();
    let file = std::fs::read(path).map_err(|err| format!("{shown}: {err}"))?;
    let (form, bytes, checkpoints) = if file.starts_with(SQLITE) {
        let wal = std::fs::read(with_suffix(path, "-wal")).ok().filter(|wal| !wal.is_empty());
        let db = Database::open(&file, wal.as_deref()).map_err(|err| format!("{shown}: {}", err.0))?;
        let Some(root) = db.table("root").map_err(|err| format!("{shown}: {}", err.0))? else {
            return Err(format!("{shown} is a database that holds no log"));
        };
        let frames = db.table("frames").map_err(|err| format!("{shown}: {}", err.0))?.unwrap_or_default();
        let checkpoints = db
            .table("checkpoints")
            .map_err(|err| format!("{shown}: {}", err.0))?
            .unwrap_or_default()
            .into_iter()
            .filter_map(|row| {
                let seq = row.columns.get(1).and_then(Column::int)?;
                let frame = row.columns.get(2).and_then(Column::blob)?.to_vec();
                Some(Checkpoint { n: row.rowid, seq, frame })
            })
            .collect();
        (Form::Sqlite, as_bytes(&root, &frames), checkpoints)
    } else {
        (Form::File, file, Vec::new())
    };
    let (keys, forgets) = match std::fs::read(with_suffix(path, ".keys")) {
        Ok(file) => read_keys(&file).map_err(|err| format!("{shown}.keys: {err}"))?,
        Err(_) => (Keys::new(), Vec::new()),
    };
    Ok(OldLog { form, bytes, checkpoints, keys, forgets })
}

fn with_suffix(path: &Path, suffix: &str) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

// The bytes of a log in SQLite in the file's form: the magic, the events said committed, the root, and every frame
// after it in their order; none when nothing has been written to it yet.
fn as_bytes(root: &[skelpy_core::log::sqlite::Row], frames: &[skelpy_core::log::sqlite::Row]) -> Vec<u8> {
    let Some(root) = root.iter().find(|row| row.rowid == 1) else { return Vec::new() };
    let frame = root.columns.get(1).and_then(Column::blob).unwrap_or_default();
    let committed = root.columns.get(2).and_then(Column::int).unwrap_or(0);
    let mut out = Vec::with_capacity(8 + frame.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&u32::try_from(committed.max(0)).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(frame);
    for row in frames {
        out.extend_from_slice(row.columns.get(1).and_then(Column::blob).unwrap_or_default());
    }
    out
}

// The keys of a database of SQLite, and the forgets it says were begun.
fn read_keys(file: &[u8]) -> Result<(Keys, Vec<(String, i64)>), String> {
    let keys = Keys::from_sqlite(file).map_err(|err| err.0)?;
    let db = Database::open(file, None).map_err(|err| err.0)?;
    let forgets = db
        .table("forgets")
        .map_err(|err| err.0)?
        .unwrap_or_default()
        .into_iter()
        .filter_map(|row| Some((row.columns.first()?.text()?.to_string(), row.columns.get(1)?.int()?)))
        .collect();
    Ok((keys, forgets))
}
