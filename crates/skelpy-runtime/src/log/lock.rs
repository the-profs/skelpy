//! The one writer of a store (docs/spec/log.md, "The lock"): the system's lock of the file `lock` in the store's
//! folder, which the system lets go of when the process that holds it ends, however it ends, so a lock is never left
//! behind; and `holder`, beside it, which says who holds it and where its server answers, for another process to ask.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// A store's lock, held until it is dropped.
pub struct Lock {
    _file: File,
    holder: PathBuf,
}

/// Who holds a store, as `holder` says it: the process, and where its server answers, in JSON.
#[derive(Debug)]
pub enum Held {
    /// Another process holds it; what its `holder` says, when it says something.
    By(Option<String>),
    /// The disk refused.
    Io(io::Error),
}

impl Lock {
    /// The lock of the store in a folder, taken; held by another process, what it says of itself.
    ///
    /// # Errors
    /// When another process holds it, or the disk refuses.
    pub fn take(dir: &Path) -> Result<Lock, Held> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(dir.join("lock"))
            .map_err(Held::Io)?;
        let holder = dir.join("holder");
        match file.try_lock() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Err(Held::By(std::fs::read_to_string(&holder).ok())),
            Err(TryLockError::Error(err)) => return Err(Held::Io(err)),
        }
        let lock = Lock { _file: file, holder };
        lock.announce(&format!("{{\"pid\":{}}}", std::process::id())).map_err(Held::Io)?;
        Ok(lock)
    }

    /// What the holder says of itself, as JSON: its process, and, for a server, the port of its operator's route, its
    /// token, and the port on which it gives the store to a new version.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn announce(&self, json: &str) -> io::Result<()> {
        let mut file = File::create(&self.holder)?;
        file.write_all(json.as_bytes())?;
        file.sync_all()
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        // What a holder said is no longer so; the system lets go of the lock with the file.
        let _ = std::fs::remove_file(&self.holder);
    }
}
