//! The one writer of a store (docs/spec/log.md, "The lock"): the system's lock of the file `lock` in the store's
//! folder, which the system lets go of when the process that holds it ends, however it ends, so a lock is never left
//! behind; `holder`, beside it, which says who holds it and where its server answers, for another process to ask; and
//! `handing`, locked by a server for as long as it gives the store to a new version, so no one else takes it between
//! the two.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

// How long the one that wants a lock waits at least for one that holds it: long enough for it to say who it is.
const LEAST: Duration = Duration::from_millis(10);
// How long the words of a holder are waited for: it writes them right after it has the lock.
const SAYS: Duration = Duration::from_millis(500);
// How long a server that is there takes at most to answer on this machine: its network is served apart from its calls.
const ANSWERS: Duration = Duration::from_millis(500);
// How long between two looks at what is waited for.
const AGAIN: Duration = Duration::from_millis(1);

/// A store's lock, held until it is dropped, or given to a new version by `hand`.
pub struct Lock {
    file: File,
    dir: PathBuf,
    // Whether what `holder` says is of this lock, and goes with it.
    says: AtomicBool,
}

/// Who holds a store, as `holder` says it: the process, and where its server answers, in JSON.
#[derive(Debug)]
pub enum Held {
    /// Another process holds it; what its `holder` says, when it says something.
    By(Option<String>),
    /// The disk refused.
    Io(io::Error),
}

/// A store let go of for a new version, which alone takes it until this is dropped: every other waits.
pub struct Handing {
    lock: Arc<Lock>,
    _mark: File,
}

// A file of a store that a lock is taken of, made when it is not there.
fn lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)
}

impl Lock {
    /// The lock of the store in a folder, taken. One held by a server that answers is not waited for; one a command
    /// writes to, a server opens, or gives to a new version, or a server that was killed has not let go of yet, is,
    /// `within` at most.
    ///
    /// # Errors
    /// When another process holds it, with what it says of itself, or the disk refuses.
    pub fn take(dir: &Path, within: Duration) -> Result<Lock, Held> {
        Lock::taken(dir, within, |lock| {
            let free = !is_locked(&dir.join("handing"));
            if !free {
                lock.unlock()?;
            }
            Ok(free)
        })
    }

    /// The lock of a store the server that held it gave to this process: only one that looks at it, or a command that
    /// had it before, is waited for, `within` at most.
    ///
    /// # Errors
    /// As `take`.
    pub fn given(dir: &Path, within: Duration) -> Result<Lock, Held> {
        Lock::taken(dir, within, |_| Ok(true))
    }

    // The lock taken once it is free, and `mine` says so of it once it is held.
    fn taken(dir: &Path, within: Duration, mine: impl Fn(&File) -> io::Result<bool>) -> Result<Lock, Held> {
        let file = lock_file(&dir.join("lock")).map_err(Held::Io)?;
        let mut began = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) if mine(&file).map_err(Held::Io)? => break,
                Ok(()) => {}
                // Those that only look share the lock, and no one holds it then: they are waited out, however long.
                Err(TryLockError::WouldBlock) => {
                    if file.try_lock_shared().is_ok() {
                        file.unlock().map_err(Held::Io)?;
                        began = Instant::now();
                    }
                }
                Err(TryLockError::Error(err)) => return Err(Held::Io(err)),
            }
            if began.elapsed() >= LEAST {
                let said = std::fs::read_to_string(dir.join("holder")).ok();
                if began.elapsed() >= within || said.as_deref().and_then(read_holder).is_some_and(|held| held.answers())
                {
                    return Err(Held::By(said));
                }
            }
            std::thread::sleep(AGAIN);
        }
        let lock = Lock { file, dir: dir.to_path_buf(), says: AtomicBool::new(false) };
        lock.announce_process().map_err(Held::Io)?;
        Ok(lock)
    }

    fn announce_process(&self) -> io::Result<()> {
        self.announce(&format!("{{\"pid\":{}}}", std::process::id()))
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
        self.says.store(true, Ordering::Relaxed);
        let mut file = options.open(self.dir.join("holder"))?;
        #[cfg(unix)]
        file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
        file.write_all(json.as_bytes())?;
        file.sync_all()
    }

    /// The store let go of for a new version, which takes it with `given`: no one else does meanwhile.
    ///
    /// # Errors
    /// When the disk refuses, and the store is held as before.
    pub fn hand(self: Arc<Lock>) -> Result<Handing, (Arc<Lock>, io::Error)> {
        let let_go = || {
            let mark = lock_file(&self.dir.join("handing"))?;
            mark.lock()?;
            // It answers no one now.
            self.announce_process()?;
            // What `holder` says from here on is of the new version.
            self.says.store(false, Ordering::Relaxed);
            self.file.unlock()?;
            Ok(mark)
        };
        match let_go() {
            Ok(mark) => Ok(Handing { lock: self, _mark: mark }),
            Err(why) => Err((self, why)),
        }
    }
}

impl Handing {
    /// The store taken back from a new version that did not take it, or gave it back; or this again, while a process
    /// holds the store.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn take_back(self) -> io::Result<Result<Arc<Lock>, Handing>> {
        match self.lock.file.try_lock() {
            Ok(()) => {
                self.lock.announce_process()?;
                Ok(Ok(self.lock))
            }
            Err(TryLockError::WouldBlock) => Ok(Err(self)),
            Err(TryLockError::Error(err)) => Err(err),
        }
    }
}

/// The server that holds a store, as its `holder` says it: its process, and where it answers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Holder {
    /// The process.
    pub pid: i64,
    /// The port it listens on, which the windows and its operator's route are at.
    pub port: Option<u16>,
    /// The token its operator's route takes from this machine.
    pub token: Option<String>,
    /// The port, on this machine alone, on which it gives the store to a new version and answers its operator's route.
    pub control: Option<u16>,
}

impl Holder {
    /// Whether it is a server, and answers. What `holder` says outlives a server that was killed, and the system lets go
    /// of its lock only once it has let go of its memory, a while in which it answers no one.
    fn answers(&self) -> bool {
        // One that says no port of this machine alone is taken at its word.
        let Some(control) = self.control else { return self.port.is_some() };
        let asked = || {
            let mut stream = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, control)), ANSWERS)?;
            stream.set_read_timeout(Some(ANSWERS))?;
            stream.write_all(b"GET / HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n")?;
            stream.read(&mut [0])
        };
        asked().is_ok_and(|read| read > 0)
    }
}

// Whether a process holds the lock of a file. It is looked at with a lock that others may share, and nothing is
// written, so those that look do not stand in the way of each other.
fn is_locked(path: &Path) -> bool {
    File::open(path).is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
}

// Whether a process holds the store in a folder, or gives it to another. The lock is looked at again after the mark:
// one that was given meanwhile is held by the new version from before the mark went.
fn is_held(dir: &Path) -> bool {
    ["lock", "handing", "lock"].iter().any(|file| is_locked(&dir.join(file)))
}

/// Who holds the store in a folder, or gives it to another: none when no process does. One that does not say who it is
/// has the process 0.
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

/// Who holds the store in a folder, once it is a server that answers: one that opens its store, takes it back, or gives
/// it to a new version, does a while after, and a command that writes to it, or a server that was killed, lets go of it.
/// After a time, whoever holds it.
#[must_use]
pub fn serving(dir: &Path, within: Duration) -> Option<Holder> {
    let until = Instant::now() + within;
    loop {
        let held = holder(dir)?;
        if held.answers() || Instant::now() > until {
            return Some(held);
        }
        std::thread::sleep(AGAIN * 10);
    }
}

// What a holder says of itself, read.
fn read_holder(said: &str) -> Option<Holder> {
    let skelpy_core::value::json::Json::Object(fields) = skelpy_core::value::json::parse_json(said).ok()? else {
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
        if *self.says.get_mut() {
            let _ = std::fs::remove_file(self.dir.join("holder"));
        }
    }
}
