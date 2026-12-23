//! The files a program was read from, watched for a change of what they hold. What reads a program is given a tree that
//! notes each file it was asked for, one that is not there among them, and each folder it listed; those are looked at
//! again and again, by their size and the time they were written, which every system says and costs no more than asking,
//! and read again only when these say they may hold something else. A file written again as it was is not a change.

use skelpy_core::package::Tree;
use skelpy_runtime::disk::DiskTree;
use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

/// How close to its writing a file was read for it to be read once more: a system may tell two writes apart by no less.
const COARSE: Duration = Duration::from_millis(2500);

/// What a file held when it was read: nothing for one that was not there, else a hash of its bytes; and what the system
/// said of it just before.
#[derive(Clone, Debug)]
struct Held {
    hash: Option<u64>,
    stamp: Option<(u64, SystemTime)>,
    read: SystemTime,
}

fn stamp_of(path: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file)?;
    Some((meta.len(), meta.modified().ok()?))
}

fn hash_of(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

impl Held {
    fn now(path: &Path) -> Held {
        let (stamp, read) = (stamp_of(path), SystemTime::now());
        let hash = stamp.and_then(|_| std::fs::read(path).ok()).map(|bytes| hash_of(&bytes));
        Held { hash, stamp, read }
    }

    // Whether the file holds what it held: read again only when it was written since, or so close to when it was read
    // that the time of a write after it may be the same.
    fn holds(&mut self, path: &Path) -> bool {
        let settled = self
            .stamp
            .is_none_or(|(_, written)| self.read.duration_since(written).is_ok_and(|between| between > COARSE));
        if settled && stamp_of(path) == self.stamp {
            return true;
        }
        let now = Held::now(path);
        let same = now.hash == self.hash;
        if same {
            *self = now;
        }
        same
    }
}

/// What a program was read from: each file asked for, and each folder listed with the names in it.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    files: BTreeMap<PathBuf, Held>,
    folders: BTreeMap<PathBuf, Vec<String>>,
}

impl Seen {
    /// Whether every file and folder is as it was seen.
    pub fn holds(&mut self) -> bool {
        self.folders.iter().all(|(path, names)| DiskTree::new(path).list("") == *names)
            && self.files.iter_mut().all(|(path, held)| held.holds(path))
    }

    /// Whether another reading read the same files and found the same in every one but one. A name in a folder that is
    /// of no file of the program, as its log is, is read by neither.
    pub fn same_but(&self, other: &Seen, but: &Path) -> bool {
        let held = |seen: &Seen| -> BTreeMap<PathBuf, Option<u64>> {
            seen.files.iter().filter(|(path, _)| *path != but).map(|(path, held)| (path.clone(), held.hash)).collect()
        };
        held(self) == held(other)
    }

    /// What a file held, as this reading found it.
    pub fn held(&self, path: &Path) -> Option<u64> {
        self.files.get(path).and_then(|held| held.hash)
    }
}

/// A folder that notes what is read of it.
pub struct Watched {
    tree: DiskTree,
    seen: Arc<Mutex<Seen>>,
}

impl Watched {
    /// The folder at a path, nothing read of it yet.
    pub fn new(root: &Path) -> Watched {
        Watched { tree: DiskTree::new(root), seen: Arc::default() }
    }

    /// What was read of it.
    pub fn seen(&self) -> Seen {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    // A file noted as it is, before it is read, so a write between the two is a change.
    fn note(&self, path: &str) {
        let full = self.tree.full(path);
        let held = Held::now(&full);
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).files.insert(full, held);
    }
}

impl Tree for Watched {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        self.note(path);
        self.tree.read(path)
    }

    fn list(&self, dir: &str) -> Vec<String> {
        let names = self.tree.list(dir);
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).folders.insert(self.tree.full(dir), names.clone());
        names
    }

    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        self.note(path);
        self.tree.bytes(path)
    }

    fn at(&self, relative: &str) -> Option<Box<dyn Tree>> {
        Some(Box::new(Watched { tree: self.tree.beside(relative), seen: self.seen.clone() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_is_of_what_a_file_holds_and_not_of_when_it_was_written() {
        let dir = std::env::temp_dir().join(format!("skelpy-watch-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        let app = dir.join("app.sky");
        std::fs::write(&app, "shared n = 0").unwrap();
        let read = || {
            let tree = Watched::new(&dir);
            tree.read("app.sky").unwrap();
            tree.read("sky.json").unwrap();
            tree.list("ui");
            tree.at("ui").unwrap().bytes("logo.svg").unwrap();
            tree.seen()
        };
        let mut seen = read();
        assert!(seen.holds());
        std::fs::write(&app, "shared n = 0").unwrap();
        assert!(seen.holds(), "written again as it was");
        // As long as it was, and within what a clock of a disk tells apart.
        std::fs::write(&app, "shared n = 1").unwrap();
        assert!(!seen.holds());
        assert!(read().same_but(&seen, &app) && read().held(&app) != seen.held(&app));
        let mut seen = read();
        std::fs::write(dir.join("ui/logo.svg"), "<svg></svg>").unwrap();
        assert!(!seen.holds(), "a file that was not there");
        let mut seen = read();
        std::fs::write(dir.join("ui/Card.skyview"), "").unwrap();
        assert!(!seen.holds(), "a name in a folder");
        assert!(read().same_but(&seen, &app), "which this reading did not read");
        let _ = std::fs::remove_dir_all(dir);
    }
}
