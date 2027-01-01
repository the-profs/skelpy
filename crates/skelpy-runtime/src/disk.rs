//! The disk: a folder of it, as the core reads a program's files, the command's and the server's; and each change the log
//! makes to it, one function for each kind, so a test stops the log at any of them. The room of a large file that lost
//! its name is given back after, by a thread of its own (`remove_in_pieces`): it changes nothing that has a name.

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

/// Bytes read from a place of a file, as many as were asked for. Where the system reads at a place, which Unix and
/// Windows do, one handle serves readers at once: each read says its place, whatever place the file is left standing
/// at. Elsewhere the file is moved there and then read, so the handle is the reader's own.
///
/// # Errors
/// What the disk said, or that the file ends before them.
pub fn read_at(file: &File, at: u64, bytes: &mut [u8]) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::FileExt::read_exact_at(file, bytes, at)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::FileExt as _;
        let (mut at, mut bytes) = (at, bytes);
        while !bytes.is_empty() {
            match file.seek_read(bytes, at) {
                Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(read) => {
                    at += read as u64;
                    bytes = &mut bytes[read..];
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
    #[cfg(not(any(unix, windows)))]
    {
        use std::io::Read as _;
        let mut file = file;
        file.seek(SeekFrom::Start(at))?;
        file.read_exact(bytes)
    }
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

/// A new file that holds these bytes, on the disk, in the place of one of its name. A large one is written a piece at
/// a time (`PIECE`), each made durable before the next, so what holds a part of it is never taken as the whole: it is
/// written under a name that is not its own and renamed, or is held to a length and a sum.
///
/// # Errors
/// What the disk said.
pub fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    whole_step()?;
    let mut file = File::create(path)?;
    let last = if IN_PIECES { bytes.len().saturating_sub(1) / PIECE * PIECE } else { 0 };
    for piece in bytes[..last].chunks(PIECE) {
        write(&mut file, piece)?;
        sync(&file)?;
    }
    write(&mut file, &bytes[last..])?;
    whole_step()?;
    file.sync_all()
}

/// How much of a large file is written, or given back to the disk, before that is made durable and the next piece
/// follows. A disk handed a whole checkpoint to write, or the room of one to take back, makes the commits of the log
/// beside it wait until it is done with all of it; handed a piece, it makes them wait for that piece. Measured with a
/// file of 32 MiB beside a log that commits (docs/design/disk.md): written whole, the slowest commit took 16 to 19 ms,
/// and a megabyte at a time 1 to 3 ms; taken away at once, 9 to 14 ms, and a megabyte at a time 2 to 5 ms.
pub const PIECE: usize = 1 << 20;

/// Whether a large file is written and given back in pieces: on Linux, where it was measured. Making a piece durable
/// is there a wait for that piece; on macOS and on Windows it is a wait for everything the disk holds unwritten, of
/// every file, which a piece at a time would pay once for each megabyte, and what that costs was not measured.
pub const IN_PIECES: bool = cfg!(target_os = "linux");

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

/// A file taken away that is passed over when it does not read, as a checkpoint is: a large one gives its room back to
/// the disk a piece at a time (`PIECE`), on a thread of its own, so what took it away waits for its name to go and no
/// longer. It is held open while it loses its name and made shorter after, so whoever reads it at that moment reads a
/// file that ends early.
///
/// # Errors
/// What the disk said.
pub fn remove_in_pieces(path: &Path) -> io::Result<()> {
    let large = IN_PIECES && fs::metadata(path).is_ok_and(|meta| meta.is_file() && meta.len() > PIECE as u64);
    let held = large.then(|| OpenOptions::new().write(true).open(path).ok()).flatten();
    remove(path)?;
    if let Some(file) = held {
        let dir = folder_of(path).to_path_buf();
        // Where no thread is made the file is closed here, and the system takes its room back at once.
        let _ = std::thread::Builder::new().name("skelpy-room".into()).spawn(move || give_back(&file, &dir));
    }
    Ok(())
}

// The room of a file that lost its name given back, a piece at a time, each made durable before the next: how many
// pieces. The folder is made durable first, so its name is gone on the disk before any of it is, and no stop leaves
// the file under its name with a part of it gone; and one that another name still holds is left whole. What fails
// here is left to the system, which gives the rest back when the file is closed. None of it is a change a test
// stops the log at: nothing that has a name changes.
fn give_back(file: &File, dir: &Path) -> u64 {
    let Ok(meta) = file.metadata() else { return 0 };
    if links(&meta) != 0 || File::open(dir).and_then(|dir| dir.sync_all()).is_err() {
        return 0;
    }
    let (mut length, mut pieces) = (meta.len(), 0);
    while length > 0 {
        length = length.saturating_sub(PIECE as u64);
        if file.set_len(length).and_then(|()| file.sync_all()).is_err() {
            break;
        }
        pieces += 1;
    }
    pieces
}

// How many names a file has: one, where the system does not say, so nothing of the file is given back there.
fn links(meta: &fs::Metadata) -> u64 {
    #[cfg(unix)]
    {
        std::os::unix::fs::MetadataExt::nlink(meta)
    }
    #[cfg(not(unix))]
    {
        let _ = meta;
        1
    }
}

// The folder a path is in: the one the process is in, for a name alone.
fn folder_of(path: &Path) -> &Path {
    path.parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."))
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
    sync_dir(folder_of(path))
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

#[cfg(test)]
mod tests {
    use super::{IN_PIECES, PIECE, Refusal, refuse, remove_in_pieces, replace_file, steps, write_file};
    use std::fs;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skelpy-pieces-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a folder");
        dir
    }

    // Bytes that say where they are, so a piece left out, or written twice, or out of its place, shows.
    fn bytes(length: usize) -> Vec<u8> {
        (0..length).map(|at| (at as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15).to_le_bytes()[7]).collect()
    }

    // The changes writing a file of a length makes: the file made, each piece before the last written and made
    // durable, the last written, and the whole made durable.
    fn changes(length: usize) -> u64 {
        let pieces = if IN_PIECES { length.div_ceil(PIECE).max(1) } else { 1 };
        1 + 2 * (pieces as u64 - 1) + 2
    }

    #[test]
    fn a_file_holds_what_was_written_and_a_large_one_is_made_durable_a_piece_at_a_time() {
        let dir = scratch("written");
        for length in [0, 1, PIECE - 1, PIECE, PIECE + 1, 2 * PIECE, 2 * PIECE + 7, 3 * PIECE] {
            let (path, held) = (dir.join(format!("{length}")), bytes(length));
            refuse(None);
            write_file(&path, &held).expect("a file");
            assert_eq!(steps(), changes(length), "a file of {length} bytes");
            assert!(fs::read(&path).expect("it reads") == held, "a file of {length} bytes");
            // One of its name gives way to it, a shorter one too.
            write_file(&path, &held[..length / 3]).expect("a file");
            assert!(fs::read(&path).expect("it reads") == held[..length / 3], "a file of {length} bytes, again");
        }
        assert_eq!((changes(PIECE), changes(PIECE + 1) > 3), (3, IN_PIECES), "a small file takes the three it took");
        refuse(None);
        fs::remove_dir_all(&dir).expect("the folder goes");
    }

    // A large file whose writing stops at any of its changes is under its name a part of what was to be written,
    // which what reads it holds to a length or passes over; and under a name it is given once it is whole, the file
    // that was there or the new one, and never a part.
    #[test]
    fn a_large_file_that_a_stop_cut_is_never_whole_and_one_it_was_to_replace_stays_until_it_is() {
        let dir = scratch("stopped");
        let (old, new) = (bytes(PIECE + 11), bytes(3 * PIECE + 7));
        let whole = changes(new.len());
        for stop in 1..=whole {
            let path = dir.join(format!("alone-{stop}"));
            refuse(Some(Refusal::From(stop)));
            assert!(write_file(&path, &new).is_err(), "stopped at change {stop}");
            refuse(None);
            let held = fs::read(&path).unwrap_or_default();
            // The last change makes the whole durable: all of it is written by then, and the writing fails all the
            // same.
            assert!(new.starts_with(&held) && (held.len() < new.len() || stop == whole), "stopped at change {stop}");
            assert_eq!(path.exists(), stop > 1, "stopped at change {stop}");
        }
        // Beside the file it takes the place of, then renamed over it, and the folder made durable.
        for stop in 1..=whole + 2 {
            let path = dir.join(format!("replaced-{stop}"));
            write_file(&path, &old).expect("the file before");
            refuse(Some(Refusal::From(stop)));
            assert!(replace_file(&path, &new).is_err(), "stopped at change {stop}");
            refuse(None);
            let held = fs::read(&path).expect("the file reads");
            assert!(if stop <= whole + 1 { held == old } else { held == new }, "stopped at change {stop}");
        }
        // A disk that is full takes a part of the first it is given, a piece where a file is written in pieces, and
        // no more.
        let path = dir.join("no-room");
        refuse(Some(Refusal::Room));
        assert!(write_file(&path, &new).is_err());
        assert_eq!(steps(), 2);
        refuse(None);
        let first = if IN_PIECES { PIECE } else { new.len() };
        assert!(fs::read(&path).expect("it reads").len() < first);
        fs::remove_dir_all(&dir).expect("the folder goes");
    }

    // The room of a file whose name is gone is given back a megabyte at a time; none of it while another name holds
    // the file, or where the folder that held its name cannot be made durable.
    #[cfg(unix)]
    #[test]
    fn the_room_of_a_file_is_given_back_in_pieces_once_no_name_holds_it() {
        use super::give_back;
        let dir = scratch("given-back");
        let held = bytes(3 * PIECE + 9);
        let (path, other) = (dir.join("one"), dir.join("other"));
        let open = |path: &PathBuf| fs::OpenOptions::new().write(true).open(path).expect("it opens");
        refuse(None);
        write_file(&path, &held).expect("a file");
        fs::hard_link(&path, &other).expect("a second name");
        let file = open(&path);
        fs::remove_file(&path).expect("its name goes");
        assert_eq!(give_back(&file, &dir), 0, "another name holds it");
        assert!(fs::read(&other).expect("it reads") == held, "it is whole under its other name");
        fs::remove_file(&other).expect("its other name goes");
        assert_eq!(give_back(&file, &dir.join("no such folder")), 0, "its folder is not made durable");
        assert_eq!(file.metadata().expect("it is held").len(), held.len() as u64);
        assert_eq!((give_back(&file, &dir), file.metadata().expect("it is held").len()), (4, 0));
        assert_eq!(steps(), changes(held.len()), "giving room back is no change of what has a name");
        fs::remove_dir_all(&dir).expect("the folder goes");
    }

    #[test]
    fn a_file_taken_away_in_pieces_is_gone_at_once_and_a_large_one_ends_early_for_who_holds_it() {
        let dir = scratch("taken");
        for length in [0, 5, PIECE, PIECE + 1, 3 * PIECE + 9] {
            let (path, held) = (dir.join(format!("{length}")), bytes(length));
            write_file(&path, &held).expect("a file");
            let open = fs::File::open(&path).expect("it opens");
            refuse(None);
            remove_in_pieces(&path).expect("it goes");
            assert_eq!(steps(), 1, "a file of {length} bytes");
            assert!(!path.exists(), "a file of {length} bytes");
            // A thread gives the room of a large one back, where files are written in pieces: who holds it open
            // sees it end early, before long. A small one is left to the system, whole for who holds it.
            let length_held = || open.metadata().expect("it is held").len();
            if IN_PIECES && length > PIECE {
                let began = std::time::Instant::now();
                while length_held() > 0 && began.elapsed() < std::time::Duration::from_secs(20) {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                assert_eq!(length_held(), 0, "a file of {length} bytes");
            } else {
                assert_eq!(length_held(), length as u64, "a file of {length} bytes");
            }
        }
        assert!(remove_in_pieces(&dir.join("never")).is_err());
        fs::remove_dir_all(&dir).expect("the folder goes");
    }
}
