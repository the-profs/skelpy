//! The one writer of a store (docs/spec/log.md, "The lock"): the system's lock of the file `lock` in the store's
//! folder, which the system lets go of when the process that holds it ends, however it ends, so a lock is never left
//! behind; and `holder`, beside it, which says who holds it and where its server answers, for another process to ask.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// How long the one that wants a lock waits out another that only looks at it, which holds it a moment.
const LOOKS: Duration = Duration::from_millis(10);
// How long the words of a holder are waited for: it writes them right after it has the lock.
const SAYS: Duration = Duration::from_millis(500);
// How long between two looks at what is waited for.
const AGAIN: Duration = Duration::from_millis(1);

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
        let until = Instant::now() + LOOKS;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(TryLockError::WouldBlock) if Instant::now() < until => std::thread::sleep(AGAIN),
                Err(TryLockError::WouldBlock) => return Err(Held::By(std::fs::read_to_string(&holder).ok())),
                Err(TryLockError::Error(err)) => return Err(Held::Io(err)),
            }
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
        // It holds the token of the operator's route: readable by the owner of the log only, as its keys are.
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&self.holder)?;
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        file.write_all(json.as_bytes())?;
        file.sync_all()
    }
}

/// The server that holds a store, as its `holder` says it: its process, and where it answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// The process.
    pub pid: i64,
    /// The port of its operator's route.
    pub port: Option<u16>,
    /// The token its operator's route takes from this machine.
    pub token: Option<String>,
    /// The port on which it gives the store to a new version.
    pub control: Option<u16>,
}

// Whether a process holds the store in a folder. It is looked at with a lock that others may share, and nothing is
// written, so those that look do not stand in the way of each other.
fn is_held(dir: &Path) -> bool {
    File::open(dir.join("lock")).is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

/// Who holds the store in a folder: none when no process does. One that does not say who it is has the process 0.
#[must_use]
pub fn holder(dir: &Path) -> Option<Holder> {
    let until = Instant::now() + SAYS;
    while is_held(dir) {
        if let Some(held) = std::fs::read_to_string(dir.join("holder")).ok().and_then(|said| read_holder(&said)) {
            return Some(held);
        }
        if Instant::now() > until {
            return Some(Holder { pid: 0, port: None, token: None, control: None });
        }
        std::thread::sleep(AGAIN);
    }
    None
}

/// Who holds the store in a folder, once it is a server that answers: one that opens its store, or takes it back, holds
/// it a while before it does, and a command that writes to it lets go of it. After a time, whoever holds it.
#[must_use]
pub fn serving(dir: &Path, within: Duration) -> Option<Holder> {
    let until = Instant::now() + within;
    loop {
        let held = holder(dir)?;
        if held.port.is_some() || Instant::now() > until {
            return Some(held);
        }
        std::thread::sleep(AGAIN * 10);
    }
}

// What a holder says of itself, read.
fn read_holder(said: &str) -> Option<Holder> {
    let skelpy_core::value::json::Json::Object(fields) = skelpy_core::value::json::parse_json(said)? else {
        return None;
    };
    let field = |name: &str| fields.iter().find(|(held, _)| held == name).map(|(_, value)| value);
    let number = |name: &str| match field(name) {
        Some(skelpy_core::value::json::Json::Int(n)) => u16::try_from(*n).ok(),
        _ => None,
    };
    let pid = match field("pid") {
        Some(skelpy_core::value::json::Json::Int(pid)) => *pid,
        _ => 0,
    };
    let token = match field("token") {
        Some(skelpy_core::value::json::Json::Text(token)) => Some(token.clone()),
        _ => None,
    };
    Some(Holder { pid, port: number("port"), token, control: number("control") })
}

impl Drop for Lock {
    fn drop(&mut self) {
        // What a holder said is no longer so; the system lets go of the lock with the file.
        let _ = std::fs::remove_file(&self.holder);
    }
}
