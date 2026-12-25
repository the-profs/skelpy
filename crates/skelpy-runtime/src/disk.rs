//! The disk: a folder of it, as the core reads a program's files, the command's and the server's; and each change the log
//! makes to it, one function for each kind, so a test stops the log at any of them.

use skelpy_core::package::{ASSET_BYTES, FILE_BYTES, Tree};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek as _, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};

/// The files of a folder on the disk.
#[derive(Clone, Debug)]
pub struct DiskTree {
    root: PathBuf,
}

impl DiskTree {
    /// The folder at a path.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> DiskTree {
        DiskTree { root: root.into() }
    }

    /// Where a path of the folder is on the disk.
    #[must_use]
    pub fn full(&self, path: &str) -> PathBuf {
        path.split('/').filter(|part| !part.is_empty()).fold(self.root.clone(), |out, part| out.join(part))
    }

    /// The folder at a path from this one.
    #[must_use]
    pub fn beside(&self, relative: &str) -> DiskTree {
        DiskTree { root: normal(&self.full(relative)) }
    }

    fn file(&self, path: &str, most: u64) -> Result<Option<PathBuf>, String> {
        let full = self.full(path);
        let Ok(meta) = std::fs::metadata(&full) else { return Ok(None) };
        if !meta.is_file() {
            return Ok(None);
        }
        if meta.len() > most {
            return Err(format!("{path} is larger than {most} bytes"));
        }
        Ok(Some(full))
    }
}

impl Tree for DiskTree {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        let Some(full) = self.file(path, FILE_BYTES)? else { return Ok(None) };
        Ok(std::fs::read(full).ok().map(|bytes| String::from_utf8_lossy(&bytes).into_owned()))
    }

    fn list(&self, dir: &str) -> Vec<String> {
        let Ok(entries) = std::fs::read_dir(self.full(dir)) else { return Vec::new() };
        let mut names: Vec<String> =
            entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect();
        names.sort();
        names
    }

    fn bytes(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let Some(full) = self.file(path, ASSET_BYTES)? else { return Ok(None) };
        Ok(std::fs::read(full).ok())
    }

    fn at(&self, relative: &str) -> Option<Box<dyn Tree>> {
        Some(Box::new(self.beside(relative)))
    }
}

/// A path with its `.` and `..` worked out, the links on the way kept: `a/../b` is `b`. One from the folder the command
/// runs in keeps the `..` that lead out of it, `../tax`.
#[must_use]
pub fn normal(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match (part, out.components().next_back()) {
            (Component::CurDir, _) | (Component::ParentDir, Some(Component::RootDir | Component::Prefix(_))) => {}
            (Component::ParentDir, Some(Component::Normal(_))) => {
                out.pop();
            }
            (part, _) => out.push(part),
        }
    }
    out
}

/// What refuses the changes of the disk this thread makes, so a test sees what each leaves: a stop of the process, or a
/// disk that is full for a moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// The change of this number and every one after it, as when the process stops there.
    From(u64),
    /// The change of this number alone, as when the disk is full for a moment.
    Only(u64),
    /// Each write of bytes, and nothing that takes no room, as when the disk is full.
    Room,
}

thread_local! {
    static REFUSED: std::cell::Cell<Option<Refusal>> = const { std::cell::Cell::new(None) };
    static STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// The changes this thread makes to the disk counted from 1 again, and refused as said.
pub fn refuse(refusal: Option<Refusal>) {
    REFUSED.set(refusal);
    STEPS.set(0);
}

/// How many changes this thread made to the disk, or tried to, since `refuse` was last called.
#[must_use]
pub fn steps() -> u64 {
    STEPS.get()
}

// A change of the disk about to be made, which takes room on it or not: refused when a test says so. Whether it is the
// first refused, which a write makes a part of.
fn step(takes_room: bool) -> Result<(), (io::Error, bool)> {
    let at = STEPS.get() + 1;
    STEPS.set(at);
    let first = match REFUSED.get() {
        Some(Refusal::From(from)) if at >= from => at == from,
        Some(Refusal::Only(only)) if at == only => true,
        Some(Refusal::Room) if takes_room => true,
        _ => return Ok(()),
    };
    Err((io::Error::from(io::ErrorKind::StorageFull), first))
}

fn whole_step() -> io::Result<()> {
    step(false).map_err(|(err, _)| err)
}

/// Bytes written to a file where it stands; one the disk refuses may have written a part of them.
///
/// # Errors
/// What the disk said.
pub fn write(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    if let Err((err, first)) = step(true) {
        if first {
            file.write_all(&bytes[..bytes.len() / 2])?;
        }
        return Err(err);
    }
    file.write_all(bytes)
}

/// Bytes that lie in one sector of a file written over it, which a disk writes whole or not at all.
///
/// # Errors
/// What the disk said.
pub fn write_sector(file: &mut File, at: u64, bytes: &[u8]) -> io::Result<()> {
    whole_step()?;
    file.seek(SeekFrom::Start(at))?;
    file.write_all(bytes)
}

/// What a file holds, on the disk.
///
/// # Errors
/// What the disk said.
pub fn sync(file: &File) -> io::Result<()> {
    whole_step()?;
    file.sync_data()
}

/// A file cut to a length, on the disk: through a handle of its own, since Windows cuts no file by one that appends.
///
/// # Errors
/// What the disk said.
pub fn cut(path: &Path, length: u64) -> io::Result<()> {
    whole_step()?;
    let file = OpenOptions::new().write(true).open(path)?;
    file.set_len(length)?;
    file.sync_all()
}

/// A new file that holds these bytes, on the disk, in the place of one of its name.
///
/// # Errors
/// What the disk said.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    whole_step()?;
    let mut file = File::create(path)?;
    write(&mut file, bytes)?;
    whole_step()?;
    file.sync_all()
}

/// A folder made, unless it is there.
///
/// # Errors
/// What the disk said.
pub fn make_dir(path: &Path) -> io::Result<()> {
    if path.is_dir() {
        return Ok(());
    }
    whole_step()?;
    fs::create_dir_all(path)
}

/// A file or a folder given another name.
///
/// # Errors
/// What the disk said.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    whole_step()?;
    fs::rename(from, to)
}

/// A second name for a file.
///
/// # Errors
/// What the disk said, as when the system makes no link.
pub fn link(from: &Path, to: &Path) -> io::Result<()> {
    whole_step()?;
    fs::hard_link(from, to)
}

/// A file taken away.
///
/// # Errors
/// What the disk said.
pub fn remove(path: &Path) -> io::Result<()> {
    whole_step()?;
    fs::remove_file(path)
}

/// A file, or a folder with all it holds, taken away: whether it was there.
///
/// # Errors
/// What the disk said.
pub fn remove_all(path: &Path) -> io::Result<bool> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
    };
    if meta.is_dir() {
        for entry in fs::read_dir(path)? {
            remove_all(&entry?.path())?;
        }
        whole_step()?;
        fs::remove_dir(path)?;
    } else {
        remove(path)?;
    }
    Ok(true)
}

/// A file written whole beside the one it takes the place of, made durable, and renamed over it.
///
/// # Errors
/// What the disk said.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut beside = path.as_os_str().to_owned();
    beside.push(".tmp");
    let beside = PathBuf::from(beside);
    write_file(&beside, bytes)?;
    rename(&beside, path)?;
    sync_dir(path.parent().unwrap_or(Path::new(".")))
}

/// What a folder holds, its new names and those it lost, made durable where the system allows it.
///
/// # Errors
/// What the disk said.
pub fn sync_dir(dir: &Path) -> io::Result<()> {
    whole_step()?;
    if cfg!(unix) {
        File::open(dir)?.sync_all()?;
    }
    Ok(())
}
