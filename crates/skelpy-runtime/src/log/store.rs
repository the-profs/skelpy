//! The store of the log ([design](../../../../docs/design/storage.md#the-store-of-the-rust-build)): a folder that holds
//! the root, the frames after it in segments with an index of their events, and the checkpoints. A commit appends its
//! frames to the last segment, and is on disk when `sync` returns; no frame is written again once it is there.
//!
//! What it `expect`s is its own: a store always has a segment, and a value of the log always has bytes.
#![allow(clippy::missing_panics_doc)]

use super::archive::{Archive, Record, anchor_of, check_file, record_of};
use super::find::{Finder, finder_bytes, terms_of};
use super::restore::RESTORED;
use super::room::{Room, zeros_at_end};
use crate::disk::{self, replace_file, sync_dir};
use skelpy_core::log::frame::{
    Found, Framed, Skimmed, begins_write, frame_into, frame_kind, frame_length, frame_with, read_frame,
    read_value_frame, salt_of, skim_frame,
};
use skelpy_core::value::codec::TooLong;
use skelpy_core::value::{Value, hex};
use std::borrow::Cow;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What a store keeps in its folder under a name a node may have, of letters, digits, and `-`
/// ([the store](../../../../docs/spec/log.md#the-store)). The log of a node that a server keeps in a folder of the
/// node's name, beside those of the other nodes it hosts, is named as none of them, so a folder of logs is told from
/// a log, and what a log keeps of itself in its folder, as `before`, from the log of a node.
pub const NAMES: [&str; 11] = [
    "root",
    "segments",
    "checkpoints",
    "archive",
    "lock",
    "holder",
    "handing",
    "forgets",
    "keys",
    "before",
    "restored",
];

/// Whether a folder holds a store: its root, or its segments when a stop left it without one.
#[must_use]
pub fn holds(dir: &Path) -> bool {
    dir.join("root").exists() || dir.join("segments").is_dir()
}

/// The first bytes of the root's file.
pub const ROOT: [u8; 4] = *b"SKR1";
/// The first bytes of a segment, each of whose writes says where it begins.
pub const SEGMENT: [u8; 4] = *b"SKS2";
/// The first bytes of a segment of a build before, whose writes do not say where they begin: it is read, and nothing
/// more is written to it.
pub const SEGMENT_BEFORE: [u8; 4] = *b"SKS1";
/// The first bytes of a checkpoint.
pub const CHECKPOINT: [u8; 4] = *b"SKC1";
/// How many bytes a segment takes before the next is begun.
pub const SEGMENT_BYTES: u64 = 64 << 20;
/// How many checkpoints are kept.
const KEPT: usize = 2;
/// A day, in milliseconds: the least time between two checkpoints the archive keeps.
pub const DAY: i64 = 86_400_000;
// How many times a copy is made again when the log changed under it.
const COPY_TRIES: usize = 32;

/// The time between two checkpoints the archive of a log kept for a time keeps: a day, or a sixty-fourth of the time
/// the log is kept when that is longer, so the archive keeps about as many as the days kept, and at most about 64.
#[must_use]
pub fn checkpoint_spacing(keep: i64) -> i64 {
    DAY.max(keep / 64)
}

/// Why a store does not open, or a write does not happen.
#[derive(Debug)]
pub enum Trouble {
    /// The disk refused.
    Io(io::Error),
    /// What is on the disk is not what the store wrote.
    Damage(String),
}

impl From<io::Error> for Trouble {
    fn from(err: io::Error) -> Trouble {
        Trouble::Io(err)
    }
}

impl std::fmt::Display for Trouble {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Trouble::Io(err) => write!(out, "{err}"),
            Trouble::Damage(why) => out.write_str(why),
        }
    }
}

fn damage<T>(why: impl Into<String>) -> Result<T, Trouble> {
    Err(Trouble::Damage(why.into()))
}

// What only looks at a log reads it while a server may be writing it. The frames of a server are written over the
// room of its last segment, so a read of that file may hold a part of it as it was before a write and a later part as
// it was after the next: a place that does not read, and a write that is whole after it, which is what damage is told
// by. Damage is there when the log is read again; a write that was under way is not. Twice more, and what is read
// then is what is said.
fn looked_again<T>(reading: Reading, mut open: impl FnMut() -> Result<T, Trouble>) -> Result<T, Trouble> {
    let mut again = if reading.looks() { 2 } else { 0 };
    loop {
        match open() {
            Err(Trouble::Damage(_)) if again > 0 => again -= 1,
            opened => return opened,
        }
    }
}

/// A checkpoint: the last frame and the last event it is of, and its value.
#[derive(Clone, Debug, PartialEq)]
pub struct Checkpoint {
    /// The last frame it is of, counted from 1 after the root.
    pub n: u64,
    /// The last event.
    pub seq: u64,
    /// What it holds.
    pub value: Value,
}

/// What a checkpoint written changed of those a store's folder holds: the frame it is of, its time, and the frames of
/// those taken away.
#[derive(Debug)]
pub struct Checkpointed {
    n: u64,
    time: Option<i64>,
    gone: Vec<u64>,
}

/// A checkpoint written in the folder of a store, beside the last, of which only the last two are kept. It reads
/// nothing a store holds in memory, so a thread that does not hold the store writes it, and the store is then told
/// (`Store::checkpointed`).
///
/// # Errors
/// When the disk refuses.
pub fn write_checkpoint(store: &Path, checkpoint: &Checkpoint) -> Result<Checkpointed, Trouble> {
    let mut bytes = CHECKPOINT.to_vec();
    bytes.extend_from_slice(&checkpoint.n.to_le_bytes());
    bytes.extend_from_slice(&checkpoint.seq.to_le_bytes());
    bytes.extend_from_slice(&framed(&checkpoint.value, None));
    let dir = store.join("checkpoints");
    // What a stop, or a disk that refused, left of a checkpoint as it was written goes first: nothing reads it, and
    // it may be as large as the state.
    for left in files_of(&dir, "tmp")? {
        disk::remove_in_pieces(&left)?;
    }
    replace_file(&dir.join(format!("{:016}.ckp", checkpoint.n)), &bytes)?;
    let time = match checkpoint.value.field("time") {
        Some(Value::Int(time)) => Some(*time),
        _ => None,
    };
    let mut held = files_of(&dir, "ckp")?;
    let mut gone = Vec::new();
    while held.len() > KEPT {
        let path = held.remove(0);
        // One that is cut short is passed over, so it gives its room back a piece at a time.
        disk::remove_in_pieces(&path)?;
        gone.extend(number_of(&path));
    }
    sync_dir(&dir)?;
    Ok(Checkpointed { n: checkpoint.n, time, gone })
}

/// A full segment of a store, as what makes it ready for the archive reads it: its first frame, its file, and how many
/// frames it holds.
#[derive(Clone, Debug)]
pub struct Full {
    first: u64,
    path: PathBuf,
    frames: u64,
}

/// A full segment ready for the archive: its record, and the bytes of its index and of its finder, each when the file
/// was not beside it. It is the store's segment whenever it is taken: a full segment is never written again.
#[derive(Debug)]
pub struct Ready {
    path: PathBuf,
    record: Record,
    index: Option<Vec<u8>>,
    finder: Option<Vec<u8>>,
}

/// A full segment made ready for the archive: its record, from its bytes, and its index and its finder where they are
/// not beside it. It reads the segment, which is 64 MiB, and nothing a store holds in memory; it writes nothing, so a
/// thread that does not hold the store makes a segment ready while the store reads and writes what is beside it, and
/// the store then writes what is missing and moves the segment (`Store::archive_segments`).
///
/// # Errors
/// When the segment does not read.
pub fn ready_segment(full: &Full, salt: Option<&[u8]>) -> Result<Ready, Trouble> {
    let bytes = fs::read(&full.path)?;
    // Its index goes with it, made when it is not there.
    let index = if full.path.with_extension("idx").exists() {
        None
    } else {
        Some(index_bytes(&index_in(&bytes, &full.path, salt)?))
    };
    // And its finder, made when it is not there, as when the store was opened from a checkpoint inside it.
    let finder = if Finder::open(&full.path.with_extension("find"), full.first)?.is_none() {
        Some(finder_in(&bytes, &full.path, full.first, salt)?)
    } else {
        None
    };
    let record = record_of(full.first, &bytes, Some(full.frames), salt)?;
    Ok(Ready { path: full.path.clone(), record, index, finder })
}

/// Of the full segments of a store's folder, those whose frames all come at or before its oldest checkpoint, made
/// ready for the archive, the first of them first, up to one that could not be: the store makes that one ready
/// itself when it moves it, and says what is wrong of it.
#[must_use]
pub fn ready_segments(store: &Path, full: &[Full], salt: Option<&[u8]>) -> Vec<Ready> {
    let oldest = files_of(&store.join("checkpoints"), "ckp").ok().and_then(|paths| number_of(paths.first()?));
    let Some(n) = oldest else { return Vec::new() };
    full.iter()
        .take_while(|full| full.first + full.frames <= n + 1)
        .map_while(|full| ready_segment(full, salt).ok())
        .collect()
}

/// What a crash cut from the end of the log, which no commit had answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// The bytes cut.
    pub bytes: u64,
    /// The frames they looked to hold, each by its length, however far it could be followed.
    pub frames: usize,
}

/// How much of a store opening reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The last checkpoint that reads, and the frames after it.
    FromCheckpoint,
    /// The frames after this one, as a checkpoint of it stands for those before.
    After(u64),
    /// Every frame after the root, whatever the checkpoints keep: for what reads the whole history.
    Whole,
    /// Every frame, as `Whole`, and a write a crash cut left where it is: for what only looks at the log.
    Look,
    /// The last checkpoint that reads and the frames after it, as `FromCheckpoint`, with the archive's chain read whole
    /// and nothing written, as `Look`: for what looks a few events up, `why` and `person`.
    Peek,
}

impl Reading {
    // Whether the store is only looked at, and nothing of it is written.
    fn looks(self) -> bool {
        matches!(self, Reading::Look | Reading::Peek)
    }
}

/// What opening a store reads.
#[derive(Debug, PartialEq)]
pub struct Opened {
    /// The root.
    pub root: Value,
    /// The last checkpoint that reads.
    pub checkpoint: Option<Checkpoint>,
    /// The frames after the checkpoint, or after the root when there is none, in their order.
    pub frames: Vec<Value>,
    /// How many bytes those frames take.
    pub grown: u64,
    /// What a crash cut from the end.
    pub cut: Option<Cut>,
}

impl Opened {
    /// The number of the last event read: of the frames, or of the checkpoint they come after.
    #[must_use]
    pub fn last_seq(&self) -> i64 {
        let held = self.checkpoint.as_ref().and_then(|one| i64::try_from(one.seq).ok()).unwrap_or(0);
        self.frames.iter().rev().find_map(seq_of).and_then(|seq| i64::try_from(seq).ok()).unwrap_or(held)
    }
}

// A segment: the number of its first frame, its path, and how long it is.
#[derive(Clone, Debug)]
struct Segment {
    first: u64,
    path: PathBuf,
    len: u64,
}

/// A store, open to be written.
pub struct Store {
    dir: PathBuf,
    salt: Option<Vec<u8>>,
    segments: Vec<Segment>,
    // The file of the last segment, which stands where its frames end, and the number of the frame it takes next.
    last: File,
    next: u64,
    // Whether the last segment is of a build before (`SEGMENT_BEFORE`): the next frame begins a segment.
    of_before: bool,
    // How long the file of the last segment is: longer than its frames when it was begun in room made ahead, whose
    // zeros the frames are written over. And the room of the next segment, which a server's store makes ahead.
    last_bytes: u64,
    room: Room,
    // How many bytes of the last segment were appended since it was last made durable.
    unsynced: u64,
    // The events of the last segment, each its `seq` and the place of its frame.
    index: Vec<(u64, u64)>,
    // What finds each event of the last segment, its hash and its `seq`, and whether it is of each of its events: one
    // opened from a checkpoint inside it did not read the events before, and its finder is made when it is archived.
    finds: Vec<(u64, u64)>,
    finds_whole: bool,
    // The archived segments up to this place were each found to have a finder, or given one.
    found_until: usize,
    // How many bytes a segment takes before the next is begun.
    segment_bytes: u64,
    // Whether the index and the finder of a segment that became full are written off the thread that appends
    // (`write_beside_off`), and the thread that is writing them.
    beside_off: bool,
    beside: Mutex<Beside>,
    // The segments moved out of `segments/`, sealed in their chain.
    archive: Option<Archive>,
    // The time of each checkpoint of `checkpoints/` by its frame, as it was written or read once.
    times: std::collections::HashMap<u64, i64>,
    trust: Trust,
}

// What of a store may be written, by what is known of what it holds on the disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Trust {
    // Everything.
    Whole,
    // Not its archive: a panic or the disk left what the store holds of it in doubt.
    NotArchive,
    // Nothing more at its end: a write the disk refused could not be cut away, so what follows the last frame is not
    // known.
    NotEnd,
    // Nothing: it was opened only to be looked at.
    Nothing,
}

// The thread that writes the index and the finder of a segment that became full, when another than the one that
// appends does, and the first frame of that segment. What reads or changes what is beside that segment waits for it
// first, and so does the end of the store; what is beside another segment is read and changed meanwhile.
#[derive(Default)]
struct Beside {
    first: u64,
    writing: Option<std::thread::JoinHandle<()>>,
}

impl Beside {
    fn wait(&mut self) {
        if let Some(writing) = self.writing.take() {
            let _ = writing.join();
        }
    }
}

impl Drop for Beside {
    fn drop(&mut self) {
        self.wait();
    }
}

// What is beside a full segment: its index, and its finder when the store read each of its events; otherwise the
// finder is made when the segment is archived.
fn write_beside(path: &Path, first: u64, index: &[(u64, u64)], finds: Option<Vec<(u64, u64)>>) -> io::Result<()> {
    replace_file(&path.with_extension("idx"), &index_bytes(index))?;
    if let Some(finds) = finds {
        replace_file(&path.with_extension("find"), &finder_bytes(first, finds))?;
    }
    Ok(())
}

fn segment_name(first: u64) -> String {
    format!("{first:016}.seg")
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut eight = [0; 8];
    eight.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(eight)
}

/// A new salt of a log, as its root says it: 16 bytes of the system's randomness, in hex.
///
/// # Panics
/// When the system gives no randomness.
#[must_use]
pub fn new_salt() -> String {
    let mut salt = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut salt).expect("the system's randomness");
    hex(&salt)
}

// The bytes of the frame of a value kept beside the log, its root or a checkpoint, summed with the salt.
fn framed(value: &Value, salt: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    frame_into(value, salt, Framed::Beside, &mut out).expect("a value of the log has bytes");
    out
}

/// The root of the store in a folder; none when there is none, or it does not read.
#[must_use]
pub fn read_root(dir: &Path) -> Option<Value> {
    one_frame(&fs::read(dir.join("root")).ok()?, ROOT, 0)
}

// The value of a file that is a magic and one frame summed with no salt, after `head` bytes of its own.
fn one_frame(bytes: &[u8], magic: [u8; 4], head: usize) -> Option<Value> {
    if !bytes.starts_with(&magic) {
        return None;
    }
    match read_value_frame(bytes, 4 + head, None) {
        Found::Frame(value, end) if end == bytes.len() => Some(value),
        _ => None,
    }
}

// The event a frame holds, by its number; none for a frame that is not an event.
fn seq_of(value: &Value) -> Option<u64> {
    if !frame_kind(value).is_empty() {
        return None;
    }
    match value.field("seq") {
        Some(Value::Int(seq)) => u64::try_from(*seq).ok(),
        _ => None,
    }
}

/// The frames of one write to a store, made before it is appended (`Store::write_of`, `Store::append_write`).
pub struct Write {
    salt: Option<Vec<u8>>,
    bytes: Vec<u8>,
    // Each event among the frames, by its number, and where its frame begins among the bytes.
    events: Vec<(u64, u64)>,
    // What finds each of those events, a hash and the event's number.
    finds: Vec<(u64, u64)>,
    frames: u64,
}

impl Write {
    /// The frame of the event of a number, its bytes written by `written` after what it is given, which gives back what
    /// finds the event (`find::terms`): for an event whose value is not made to be written.
    ///
    /// # Errors
    /// When the event has no bytes: nothing of it is then in the write.
    pub fn event(
        &mut self,
        seq: u64,
        written: impl FnOnce(&mut Vec<u8>) -> Result<Vec<u64>, TooLong>,
    ) -> Result<(), TooLong> {
        let place = self.bytes.len() as u64;
        let framed = self.framed();
        let mut finds = Vec::new();
        frame_with(self.salt.as_deref(), framed, &mut self.bytes, |out| written(out).map(|found| finds = found))?;
        self.events.push((seq, place));
        self.finds.extend(finds.into_iter().map(|hash| (hash, seq)));
        self.frames += 1;
        Ok(())
    }

    /// How many frames it holds.
    #[must_use]
    pub fn frames(&self) -> u64 {
        self.frames
    }

    // The first frame of a write says so.
    fn framed(&self) -> Framed {
        if self.bytes.is_empty() { Framed::First } else { Framed::Log }
    }
}

impl Store {
    /// A new store, in a folder that is not there, or that holds nothing but what a stop left of one begun: its root is
    /// written last, once the rest is on the disk, so a folder is a store from the moment it holds one.
    ///
    /// # Errors
    /// When the folder holds a store or anything else, or the disk refuses.
    pub fn create(dir: &Path, root: &Value) -> Result<Store, Trouble> {
        unbegun(dir)?;
        disk::make_dir(dir)?;
        disk::make_dir(&dir.join("segments"))?;
        disk::make_dir(&dir.join("checkpoints"))?;
        let segment = first_segment(dir)?;
        write_root(dir, root)?;
        if let Some(beside) = dir.parent().filter(|beside| !beside.as_os_str().is_empty()) {
            sync_dir(beside)?;
        }
        let last = writable(&segment.path, segment.len)?;
        Ok(Store {
            dir: dir.to_path_buf(),
            salt: salt_of(root),
            segments: vec![segment],
            last,
            next: 1,
            of_before: false,
            last_bytes: HEAD,
            room: Room::default(),
            unsynced: 0,
            index: Vec::new(),
            finds: Vec::new(),
            finds_whole: true,
            found_until: 0,
            segment_bytes: SEGMENT_BYTES,
            beside_off: false,
            beside: Mutex::default(),
            archive: None,
            times: std::collections::HashMap::new(),
            trust: Trust::Whole,
        })
    }

    /// A store opened: its root, its last checkpoint that reads, and the frames after it, or every frame after the root. A frame cut short at the end
    /// of the last segment is a write a crash cut, which no commit answered, and is cut away.
    ///
    /// # Errors
    /// When what is on the disk is damaged, or the disk refuses.
    pub fn open(dir: &Path, reading: Reading) -> Result<(Store, Opened), Trouble> {
        looked_again(reading, || Self::open_once(dir, reading))
    }

    #[allow(clippy::too_many_lines)]
    fn open_once(dir: &Path, reading: Reading) -> Result<(Store, Opened), Trouble> {
        if dir.join(RESTORED).exists() {
            return damage(format!(
                "a copy was being put back in {} when the process stopped: the next server or command that writes to the log finishes it",
                dir.display()
            ));
        }
        let Some(root) = one_frame(&fs::read(dir.join("root"))?, ROOT, 0) else {
            return damage(format!("the root of {} is unreadable", dir.display()));
        };
        let salt = salt_of(&root);
        if !reading.looks() {
            disk::make_dir(&dir.join("checkpoints"))?;
        }
        let (checkpoint, from) = starting(dir, reading)?;
        let archive = open_archive(dir, &root, reading, salt.as_deref())?;
        let mut segments = begun_segments(dir, reading.looks())?;
        if segments.is_empty() {
            // A build before format 6 wrote the root of a new store before its first segment, and a stop left it so.
            let written = archive.is_some() || !matches!(root.field("seq"), Some(Value::Int(0)));
            if written || reading.looks() {
                return damage(format!("{} has no segment", dir.display()));
            }
            segments.push(first_segment(dir)?);
        }
        let mut frames = Vec::new();
        let mut grown = 0;
        if let Some(archive) = &archive {
            grown += archived_frames(archive, from, salt.as_deref(), reading == Reading::Look, &mut frames)?;
        }
        let mut index = Vec::new();
        let (mut finds, mut finds_whole) = (Vec::new(), true);
        let mut cut = None;
        let (mut of_before, mut last_bytes) = (false, 0);
        let mut expected = archive.as_ref().map_or(1, Archive::end);
        let firsts: Vec<u64> = segments.iter().map(|segment| segment.first).collect();
        let count = segments.len();
        for (at, segment) in segments.iter_mut().enumerate() {
            if segment.first != expected {
                return damage(format!(
                    "{} begins at frame {}, and frame {expected} was next",
                    segment.path.display(),
                    segment.first
                ));
            }
            let last = at + 1 == count;
            // A full segment whose frames all come before the checkpoint is not read: opening reads what is after it.
            // Its length is its file's, since only the last segment can be cut short.
            if !last && firsts[at + 1] <= from + 1 {
                segment.len = fs::metadata(&segment.path)?.len();
                expected = firsts[at + 1];
                continue;
            }
            let bytes = fs::read(&segment.path)?;
            if !is_segment(&bytes, segment.first) {
                return damage(format!("{} is not a segment", segment.path.display()));
            }
            of_before = bytes.starts_with(&SEGMENT_BEFORE);
            last_bytes = bytes.len() as u64;
            let mut place = 12usize;
            let mut n = segment.first;
            loop {
                // A frame the checkpoint stands for is skimmed: its sum checked and its event's number read, and no
                // value made of it.
                if n <= from
                    && let Skimmed::Frame(seq, next) = skim_frame(&bytes, place, salt.as_deref())
                {
                    if last && let Some(seq) = seq {
                        index.push((seq, place as u64));
                        finds_whole = false;
                    }
                    n += 1;
                    place = next;
                    continue;
                }
                if let Found::Frame(value, next) = read_frame(&bytes, place, salt.as_deref()) {
                    if last && let Some(seq) = seq_of(&value) {
                        index.push((seq, place as u64));
                        finds.extend(terms_of(&value).into_iter().map(|hash| (hash, seq)));
                    }
                    if n > from {
                        frames.push(value);
                        grown += (next - place) as u64;
                    }
                    n += 1;
                    place = next;
                    continue;
                }
                if place == bytes.len() {
                    break;
                }
                // Where what was written ends: after it there are only zeros, those of a segment made longer than
                // its frames, ahead of them. Zeros alone are room however few are left of it; fewer than a frame's
                // after other bytes are counted with what was written, since what a crash left of a frame may end
                // in some. A segment of a build before was never made longer than its frames.
                let after = &bytes[place..];
                let zeros = zeros_at_end(after);
                let ends_it = of_before || (zeros < 8 && zeros < after.len());
                let written = if ends_it { bytes.len() } else { bytes.len() - zeros };
                if last && written == place {
                    break;
                }
                // A write a crash cut has nothing after it that the disk held before it was written. Where each
                // write says where it begins, that is a later write: the frames of the same write may be whole
                // after one that is not, since a disk writes the parts of a write in any order. In a segment of a
                // build before it is any whole frame: a frame that has one after it, though its length says it is
                // cut short, is one whose length was changed.
                let later = || {
                    let salt = salt.as_deref();
                    (place + 1..written.saturating_sub(7)).any(|at| {
                        (of_before || begins_write(&bytes, at))
                            && matches!(read_frame(&bytes, at, salt), Found::Frame(..))
                    })
                };
                if !last || later() {
                    return damage(format!("unreadable log record at byte {place} of {}", segment.path.display()));
                }
                // The end of the last segment, cut by a crash: cut away, so the next commit follows the last that was
                // whole.
                cut = Some(Cut { bytes: (written - place) as u64, frames: tail_frames(&bytes[..written], place) });
                if !reading.looks() {
                    disk::cut(&segment.path, place as u64)?;
                    last_bytes = place as u64;
                }
                break;
            }
            segment.len = place as u64;
            expected = n;
        }
        let (path, end) = segments.last().map(|last| (last.path.clone(), last.len)).expect("a segment");
        let last = if reading.looks() { File::open(&path)? } else { writable(&path, end)? };
        let mut times = std::collections::HashMap::new();
        if let Some(checkpoint) = &checkpoint
            && let Some(Value::Int(time)) = checkpoint.value.field("time")
        {
            times.insert(checkpoint.n, *time);
        }
        let store = Store {
            dir: dir.to_path_buf(),
            salt,
            segments,
            last,
            next: expected,
            of_before,
            last_bytes,
            room: Room::default(),
            unsynced: 0,
            index,
            finds,
            finds_whole,
            found_until: 0,
            segment_bytes: SEGMENT_BYTES,
            beside_off: false,
            beside: Mutex::default(),
            archive,
            times,
            trust: if reading.looks() { Trust::Nothing } else { Trust::Whole },
        };
        Ok((store, Opened { root, checkpoint, frames, grown, cut }))
    }

    /// The store, with segments of this many bytes, as a test of many segments asks.
    #[must_use]
    pub fn with_segment_bytes(mut self, bytes: u64) -> Store {
        self.segment_bytes = bytes;
        self
    }

    /// Segments of this many bytes from now on, as a test of many segments asks of a store that is open.
    pub fn set_segment_bytes(&mut self, bytes: u64) {
        self.segment_bytes = bytes;
    }

    /// From now on the store keeps the room of its next segment made ahead, where room is made
    /// (`room::MADE_AHEAD`): a server's commits then wait for their own bytes (`room`). A log whose segments hold
    /// less than a sixty-fourth of a segment, a megabyte of 64, and that has moved none to its archive, has no room
    /// made: it is hardly written, and room is as long as a segment whatever the log holds. A last segment that has
    /// no room, as the first of a log, one a crash cut, and one written again while no room was there, gives way to
    /// the next once that has room and this one holds its sixty-fourth, so the segments that are shorter than the
    /// others are few.
    pub fn make_room_ahead(&mut self) {
        self.room.on();
        self.want_room();
    }

    // The least that is worth room, and that a segment left for the next one's room holds: a sixty-fourth of a
    // segment.
    fn least(&self) -> u64 {
        self.segment_bytes / 64
    }

    // The room of the next segment made, when the store keeps one and has none, and the log is worth it: its
    // segments hold the least that is, or frames before them were moved to the archive.
    fn want_room(&mut self) {
        let moved = self.segments.first().is_some_and(|first| first.first > 1);
        let worth = moved || self.segments.iter().map(|segment| segment.len).sum::<u64>() >= self.least();
        if worth && self.room.wanted() {
            self.room.make(&self.dir.join("segments"), self.segment_bytes, HEAD);
        }
    }

    /// Whether the room of the next segment is there, once what is making it is done: what a test waits for.
    pub fn room_made(&mut self) -> bool {
        self.room.wait()
    }

    /// How many bytes of the file of the last segment its frames take, with its head: what follows them, in a file
    /// that is longer, is room not yet written over.
    #[must_use]
    pub fn written(&self) -> u64 {
        self.segments.last().map_or(0, |last| last.len)
    }

    /// From now on the index and the finder of a segment that became full are written by another thread than the
    /// one that appends: putting in order what finds the events of 64 MiB of them takes tens of milliseconds, which a
    /// server does not stop for. Neither is needed for the log to be right: one that is not there is made from its
    /// segment when it is asked for.
    pub fn write_beside_off(&mut self) {
        self.beside_off = true;
    }

    // What is beside a full segment is there, or will not be: the thread that was writing it is done. Asked of one
    // segment, by its first frame, it waits for nothing while the thread writes what is beside another: a server's
    // thread stops for those tens of milliseconds only when it reads or moves that very segment.
    fn settle(&self, of: Option<u64>) {
        let mut beside = self.beside.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if of.is_none_or(|first| beside.first == first) {
            beside.wait();
        }
    }

    /// Its folder.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The salt its frames are summed with, which its root says.
    #[must_use]
    pub fn salt(&self) -> Option<&[u8]> {
        self.salt.as_deref()
    }

    /// The number the next frame takes.
    #[must_use]
    pub fn next(&self) -> u64 {
        self.next
    }

    /// Frames appended to the last segment, one write, which is on disk when `sync` returns, or when the next write
    /// is appended: the frames of a commit, or of the commits of a turn, which share it. A write the disk refuses leaves
    /// the segment as it was: what of it was written is cut away, and where that is refused too, nothing more is
    /// appended. How many bytes the frames take in the segment.
    ///
    /// # Errors
    /// When the disk refuses, or refused to cut an earlier write away.
    pub fn append(&mut self, values: &[Value]) -> Result<u64, Trouble> {
        self.append_write(&self.write_of(values))
    }

    /// A write of this store that begins with the frames of these values, to which the frames of events are then
    /// given (`Write::event`) before it is appended: what is written of each is made once.
    ///
    /// # Panics
    /// When a value has no bytes, which a value of a log has.
    #[must_use]
    pub fn write_of(&self, values: &[Value]) -> Write {
        let mut write =
            Write { salt: self.salt.clone(), bytes: Vec::new(), events: Vec::new(), finds: Vec::new(), frames: 0 };
        for value in values {
            if let Some(seq) = seq_of(value) {
                write.events.push((seq, write.bytes.len() as u64));
                write.finds.extend(terms_of(value).into_iter().map(|hash| (hash, seq)));
            }
            let framed = write.framed();
            frame_into(value, write.salt.as_deref(), framed, &mut write.bytes).expect("a value of the log has bytes");
            write.frames += 1;
        }
        write
    }

    /// The frames of a write appended, as `append` appends those of values.
    ///
    /// # Errors
    /// As `append`.
    pub fn append_write(&mut self, write: &Write) -> Result<u64, Trouble> {
        if matches!(self.trust, Trust::NotEnd | Trust::Nothing) {
            return damage("an earlier write was left half made, and is cut away when the log is next opened");
        }
        // The first frame of a write says that every frame before it was on the disk when it was written, so the
        // write before is put there first: what opening finds after a frame that does not read tells a write a crash
        // cut from damage by it.
        if self.unsynced > 0 {
            self.sync()?;
        }
        // The next segment is begun when the last is full, or is of a build before; and when the last has no room
        // left and the next has: its frames would make its file longer, and the next one's are written over zeros.
        // One that holds a frame is not left shorter than a sixty-fourth of a segment for that.
        let (first, end) = self.segments.last().map(|last| (last.first, last.len)).expect("a segment");
        let short = first < self.next && end < self.least();
        let roomless = end >= self.last_bytes && !short && self.room.ready();
        if self.of_before || end >= self.segment_bytes || roomless {
            self.begin_segment()?;
        }
        let segment = self.segments.last_mut().expect("a segment");
        let (indexed, found) = (self.index.len(), self.finds.len());
        let bytes = &write.bytes;
        self.index.extend(write.events.iter().map(|(seq, place)| (*seq, segment.len + place)));
        self.finds.extend_from_slice(&write.finds);
        if let Err(err) = disk::write(&mut self.last, bytes) {
            self.index.truncate(indexed);
            self.finds.truncate(found);
            // What was written of it is cut away, with what room the segment had, and the file stands again where
            // its frames end.
            let cut = disk::cut(&segment.path, segment.len);
            self.last_bytes = segment.len;
            if cut.and_then(|()| self.last.seek(SeekFrom::Start(segment.len))).is_err() {
                self.trust = Trust::NotEnd;
            }
            return Err(err.into());
        }
        segment.len += bytes.len() as u64;
        self.last_bytes = self.last_bytes.max(segment.len);
        self.unsynced += bytes.len() as u64;
        self.next += write.frames;
        self.want_room();
        Ok(bytes.len() as u64)
    }

    /// Whether what follows its last frame is not known, a write the disk refused having been left half made: nothing is
    /// appended until the log is opened again, which cuts it away.
    #[must_use]
    pub fn in_doubt(&self) -> bool {
        self.trust == Trust::NotEnd
    }

    /// What was appended, on disk. When the disk refuses, what it holds of it is not known: it is cut away, so the log
    /// opened again does not take it for written, and nothing more is appended until it is.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn sync(&mut self) -> Result<(), Trouble> {
        if let Err(err) = disk::sync(&self.last) {
            self.trust = Trust::NotEnd;
            let segment = self.segments.last().expect("a segment");
            let _ = disk::cut(&segment.path, segment.len - self.unsynced);
            return Err(err.into());
        }
        self.unsynced = 0;
        Ok(())
    }

    // The last segment left: its index written, and a new one begun with the next frame, in the room made ahead for it
    // or written whole beside its place and moved there, so a segment is there with its head or not at all. A last
    // segment that holds no frame gives its name to the one begun, and nothing is written beside it.
    fn begin_segment(&mut self) -> Result<(), Trouble> {
        self.sync()?;
        let full = self.segments.last().expect("a segment");
        let (full_path, first, end) = (full.path.clone(), full.first, full.len);
        let held = first < self.next;
        if held {
            // Only the last segment is longer than its frames: room that this one did not use is cut away before
            // there is a segment after it.
            if self.last_bytes > end {
                disk::cut(&full_path, end)?;
                self.last_bytes = end;
            }
            if !self.beside_off {
                write_beside(&full_path, first, &self.index, self.finds_whole.then(|| self.finds.clone()))?;
            }
        }
        let path = self.dir.join("segments").join(segment_name(self.next));
        self.put_last(&path, &segment_head(self.next))?;
        self.of_before = false;
        if !held {
            self.segments.pop();
        }
        self.segments.push(Segment { first: self.next, path, len: HEAD });
        if held && self.beside_off {
            // The next segment is there, so nothing more is appended to the full one: what the store holds of it is
            // given to a thread that writes it, one segment's at a time. Where no thread starts, it is not written.
            self.settle(None);
            // What the store holds of the next segment has room from the first for as much as it held of this one: a
            // list that grows is moved each time it doubles, a millisecond or two of the thread that appends with
            // what finds the events of 64 MiB.
            let (indexed, found) = (self.index.len(), self.finds.len());
            let index = std::mem::replace(&mut self.index, Vec::with_capacity(indexed));
            let finds = std::mem::replace(&mut self.finds, Vec::with_capacity(found));
            let finds = self.finds_whole.then_some(finds);
            let write = move || drop(write_beside(&full_path, first, &index, finds));
            let writing = std::thread::Builder::new().name("skelpy-segment".into()).spawn(write).ok();
            *self.beside.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Beside { first, writing };
        } else {
            self.index.clear();
            self.finds.clear();
        }
        self.finds_whole = true;
        Ok(())
    }

    // The last segment put at its place as it is begun, and opened to be written after its bytes: in the room of the
    // next segment when it is there, and otherwise whole beside its place and moved there. When the disk refuses, the
    // segment may be under its name already while this store holds what was there before it: nothing more is appended
    // until the log is opened again, which reads what is there.
    fn put_last(&mut self, path: &Path, bytes: &[u8]) -> Result<(), Trouble> {
        let put = self.room.put(&self.dir.join("segments"), path, bytes);
        match put.and_then(|length| Ok((length, writable(path, bytes.len() as u64)?))) {
            Ok((length, last)) => {
                self.last_bytes = length;
                self.last = last;
                Ok(())
            }
            Err(err) => {
                self.trust = Trust::NotEnd;
                Err(err.into())
            }
        }
    }

    /// The event of this number, read from its segment at the place its index says, and only its bytes. The index of a
    /// full segment that is not there, or does not say where the event is, as when a process stopped before it was
    /// written, is made again from the segment.
    ///
    /// # Errors
    /// When its segment does not read.
    pub fn event(&self, seq: u64) -> Result<Option<Value>, Trouble> {
        // An event the archive held when its segments were archived is in the archive, if it is still kept.
        if let Some(archive) = &self.archive
            && seq <= archive.archived_until()
        {
            return self.archived_event(archive, seq);
        }
        // The events of a segment come after those of the segments before it: the first that begins at or before the
        // event is the one that holds it, if any does.
        let (last, full) = self.segments.split_last().expect("a segment");
        if self.index.first().is_some_and(|(first, _)| *first <= seq) {
            if let Some(value) = self.at_index(last, &self.index, seq)? {
                return Ok(Some(value));
            }
            return if self.index.last().is_some_and(|(held, _)| *held >= seq) {
                damage(format!("the event {seq} is not where its index says"))
            } else {
                Ok(None)
            };
        }
        for segment in full.iter().rev() {
            match self.place_of(segment, seq)? {
                Place::Before => continue,
                Place::At(place) => {
                    if let Some(value) = self.frame_of(segment, place, seq)? {
                        return Ok(Some(value));
                    }
                }
                Place::Absent => {}
            }
            let index = self.make_index(segment)?;
            return self.at_index(segment, &index, seq);
        }
        Ok(None)
    }

    // An event of the archive: the one segment whose events went round it when it was archived, found by a binary
    // search of the records, and its index read. An index that does not say where the event is, or does not read, is
    // made again from its segment; one that does not hold it says it was removed.
    fn archived_event(&self, archive: &Archive, seq: u64) -> Result<Option<Value>, Trouble> {
        let Some(one) = archive.holding(seq)? else { return Ok(None) };
        let Some(path) = &one.path else { return Ok(None) };
        let segment = Segment { first: one.first, path: path.clone(), len: one.bytes };
        let Place::At(place) = self.place_of(&segment, seq)? else { return Ok(None) };
        if let Some(value) = self.frame_of(&segment, place, seq)? {
            return Ok(Some(value));
        }
        let index = self.make_index(&segment)?;
        self.at_index(&segment, &index, seq)
    }

    // The segments of the archive that have a file, as segments to read.
    fn archived_segments(&self) -> Result<Vec<Segment>, Trouble> {
        let Some(archive) = &self.archive else { return Ok(Vec::new()) };
        Ok(archive
            .all()?
            .iter()
            .filter_map(|one| one.path.clone().map(|path| Segment { first: one.first, path, len: one.bytes }))
            .collect())
    }

    /// The archive, when the store has one.
    #[must_use]
    pub fn archive(&self) -> Option<&Archive> {
        self.archive.as_ref()
    }

    /// The last event the archive held when its segments were archived: an event at or before it is not in
    /// `segments/`.
    #[must_use]
    pub fn archived_until(&self) -> u64 {
        self.archive.as_ref().map_or(0, Archive::archived_until)
    }

    // The event of a number at the place an index says, when it is there.
    fn at_index(&self, segment: &Segment, index: &[(u64, u64)], seq: u64) -> Result<Option<Value>, Trouble> {
        let Ok(found) = index.binary_search_by_key(&seq, |(seq, _)| *seq) else { return Ok(None) };
        self.frame_of(segment, index[found].1, seq)
    }

    // The event at a place of a segment, when the frame there is the one of that event.
    fn frame_of(&self, segment: &Segment, place: u64, seq: u64) -> Result<Option<Value>, Trouble> {
        let frame = frame_in(&File::open(&segment.path)?, place, self.salt.as_deref())?;
        Ok(frame.filter(|value| seq_of(value) == Some(seq)))
    }

    // Where the index of a full segment says an event is, read at the place of the event in it and not whole: the
    // index of 64 MiB of events is megabytes, and one event is asked for. An index that is not there, or is not one,
    // is made again from its segment.
    fn place_of(&self, segment: &Segment, seq: u64) -> Result<Place, Trouble> {
        self.settle(Some(segment.first));
        match place_in(&segment.path.with_extension("idx"), seq) {
            Ok(place) => Ok(place),
            Err(Trouble::Io(err)) if err.kind() == io::ErrorKind::NotFound => {
                Ok(place_among(&self.make_index(segment)?, seq))
            }
            Err(Trouble::Damage(_)) => Ok(place_among(&self.make_index(segment)?, seq)),
            Err(other) => Err(other),
        }
    }

    // The index of a full segment, or the one made from it when it has none.
    fn index_of(&self, segment: &Segment) -> Result<Vec<(u64, u64)>, Trouble> {
        self.settle(Some(segment.first));
        match read_index(&segment.path.with_extension("idx")) {
            Ok(index) => Ok(index),
            Err(Trouble::Io(err)) if err.kind() == io::ErrorKind::NotFound => self.make_index(segment),
            Err(Trouble::Damage(_)) => self.make_index(segment),
            Err(other) => Err(other),
        }
    }

    // The index of a full segment made from its frames, and written beside it, unless the log is only looked at.
    fn make_index(&self, segment: &Segment) -> Result<Vec<(u64, u64)>, Trouble> {
        let index = make_index_of(&segment.path, self.salt.as_deref())?;
        if self.trust != Trust::Nothing {
            replace_file(&segment.path.with_extension("idx"), &index_bytes(&index))?;
        }
        Ok(index)
    }

    /// Each frame after the root, in order, a segment read at a time.
    ///
    /// # Errors
    /// When a segment does not read, or what `visit` says.
    pub fn each_frame(&self, visit: &mut dyn FnMut(Value) -> Result<(), Trouble>) -> Result<(), Trouble> {
        for segment in self.archived_segments()?.iter().chain(&self.segments) {
            let bytes = fs::read(&segment.path)?;
            let end = usize::try_from(segment.len).unwrap_or(usize::MAX).min(bytes.len());
            let mut place = 12;
            while place < end {
                let Found::Frame(value, next) = read_frame(&bytes, place, self.salt.as_deref()) else {
                    return damage(format!("unreadable log record at byte {place} of {}", segment.path.display()));
                };
                visit(value)?;
                place = next;
            }
        }
        Ok(())
    }

    /// The events up to this number, in their order, read from the segments that hold them.
    ///
    /// # Errors
    /// When a segment does not read.
    pub fn events_until(&self, seq: u64) -> Result<Vec<Value>, Trouble> {
        let mut out = Vec::new();
        for segment in self.archived_segments()?.iter().chain(&self.segments) {
            let bytes = fs::read(&segment.path)?;
            let end = usize::try_from(segment.len).unwrap_or(usize::MAX).min(bytes.len());
            let mut place = 12;
            while place < end {
                let Found::Frame(value, next) = read_frame(&bytes, place, self.salt.as_deref()) else {
                    return damage(format!("unreadable log record at byte {place} of {}", segment.path.display()));
                };
                match seq_of(&value) {
                    Some(at) if at > seq => return Ok(out),
                    Some(_) => out.push(value),
                    None => {}
                }
                place = next;
            }
        }
        Ok(out)
    }

    /// The events up to this number that one of these hashes may find (`super::find`), in their order: of a segment
    /// with a finder, those it names, each read alone at the place its index says, so a segment that holds none of them
    /// costs a look at its finder; of one without, as one a build before finders archived, and of the last, each event
    /// up to the number read. Two things may share a hash: what asks holds each event to what it asked.
    ///
    /// # Errors
    /// When a segment does not read.
    pub fn found(&self, hashes: &[u64], until: u64) -> Result<Vec<Value>, Trouble> {
        let mut hashes = hashes.to_vec();
        hashes.sort_unstable();
        hashes.dedup();
        let mut out = Vec::new();
        if let Some(archive) = &self.archive {
            for one in archive.all()? {
                if one.events == 0 || one.kept == 0 {
                    continue;
                }
                if one.first_seq > until {
                    return Ok(out);
                }
                let Some(path) = &one.path else { continue };
                let segment = Segment { first: one.first, path: path.clone(), len: one.bytes };
                self.found_in(&segment, None, &hashes, until, &mut out)?;
            }
        }
        let count = self.segments.len();
        for (at, segment) in self.segments.iter().enumerate() {
            let last = at + 1 == count;
            let index = if last { Some(&self.index) } else { None };
            if last && index.is_some_and(|index| index.first().is_none_or(|(first, _)| *first > until)) {
                break;
            }
            self.found_in(segment, index.filter(|_| self.finds_whole), &hashes, until, &mut out)?;
        }
        Ok(out)
    }

    // The events of one segment up to a number that the hashes may find: by its finder, by what the store holds of the
    // last segment, or each read.
    fn found_in(
        &self,
        segment: &Segment,
        last: Option<&Vec<(u64, u64)>>,
        hashes: &[u64],
        until: u64,
        out: &mut Vec<Value>,
    ) -> Result<(), Trouble> {
        let seqs = if let Some(index) = last {
            let mut seqs: Vec<u64> = self
                .finds
                .iter()
                .filter(|(hash, seq)| *seq <= until && hashes.binary_search(hash).is_ok())
                .map(|(_, seq)| *seq)
                .collect();
            seqs.sort_unstable();
            seqs.dedup();
            Some((seqs, Cow::Borrowed(index.as_slice())))
        } else if self.segments.last().is_some_and(|held| held.first == segment.first) {
            None
        } else {
            self.settle(Some(segment.first));
            match Finder::open(&segment.path.with_extension("find"), segment.first)? {
                Some(mut finder) => {
                    let mut seqs = finder.seqs(hashes)?;
                    seqs.retain(|seq| *seq <= until);
                    let index = if seqs.is_empty() { Vec::new() } else { self.index_of(segment)? };
                    Some((seqs, Cow::Owned(index)))
                }
                None => None,
            }
        };
        let Some((seqs, index)) = seqs else {
            // Each event read, up to the number.
            let bytes = fs::read(&segment.path)?;
            let end = usize::try_from(segment.len).unwrap_or(usize::MAX).min(bytes.len());
            let mut place = 12;
            while place < end {
                let Found::Frame(value, next) = read_frame(&bytes, place, self.salt.as_deref()) else {
                    return damage(format!("unreadable log record at byte {place} of {}", segment.path.display()));
                };
                match seq_of(&value) {
                    Some(seq) if seq > until => return Ok(()),
                    Some(_) if terms_of(&value).iter().any(|hash| hashes.binary_search(hash).is_ok()) => {
                        out.push(value);
                    }
                    _ => {}
                }
                place = next;
            }
            return Ok(());
        };
        if seqs.is_empty() {
            return Ok(());
        }
        let mut file = File::open(&segment.path)?;
        // Most of a segment's events found, it is read whole once rather than an event at a time.
        let whole = if seqs.len() * 4 >= index.len() {
            let mut bytes = Vec::new();
            std::io::Read::read_to_end(&mut file, &mut bytes)?;
            Some(bytes)
        } else {
            None
        };
        let mut index = index;
        let mut made = false;
        for seq in seqs {
            // An event the index does not hold was removed from the segment.
            while let Ok(at) = index.binary_search_by_key(&seq, |(held, _)| *held) {
                let value = match &whole {
                    Some(bytes) => {
                        match usize::try_from(index[at].1).map(|place| read_frame(bytes, place, self.salt.as_deref())) {
                            Ok(Found::Frame(value, _)) => Some(value),
                            _ => None,
                        }
                    }
                    None => frame_in(&file, index[at].1, self.salt.as_deref())?,
                };
                if let Some(value) = value.filter(|value| seq_of(value) == Some(seq)) {
                    out.push(value);
                    break;
                }
                // An index a stop left out of date is made again from its segment, once.
                if made {
                    return damage(format!("the event {seq} is not where its index says"));
                }
                index = Cow::Owned(self.make_index(segment)?);
                made = true;
            }
        }
        Ok(())
    }

    /// Each archived segment that has no finder given one, a segment a build before finders archived, until the
    /// segments read for it hold this many bytes, past which the rest wait for the next time. Whether any was.
    ///
    /// # Errors
    /// When a segment does not read, or the disk refuses.
    pub fn find_unfound(&mut self, bytes: u64) -> Result<bool, Trouble> {
        if self.trust != Trust::Whole {
            return Ok(false);
        }
        let Some(archive) = &self.archive else { return Ok(false) };
        let segments = archive.all()?;
        let mut read = 0;
        let mut made = false;
        while let Some(one) = segments.get(self.found_until) {
            if let Some(path) = &one.path {
                let find = path.with_extension("find");
                if Finder::open(&find, one.first)?.is_none() {
                    if read >= bytes {
                        break;
                    }
                    let segment = Segment { first: one.first, path: path.clone(), len: one.bytes };
                    replace_file(&find, &make_finder_of(&segment.path, segment.first, self.salt.as_deref())?)?;
                    read += one.bytes;
                    made = true;
                }
            }
            self.found_until += 1;
        }
        Ok(made)
    }

    /// A checkpoint written, beside the last, of which only the last two are kept.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn checkpoint(&mut self, checkpoint: &Checkpoint) -> Result<(), Trouble> {
        let written = write_checkpoint(&self.dir, checkpoint)?;
        self.checkpointed(&written);
        Ok(())
    }

    /// A checkpoint that was written in the store's folder (`write_checkpoint`), which the store is told of: it keeps
    /// the time of each checkpoint that is there.
    pub fn checkpointed(&mut self, written: &Checkpointed) {
        if let Some(time) = written.time {
            self.times.insert(written.n, time);
        }
        for n in &written.gone {
            self.times.remove(n);
        }
    }

    /// The root written again, whole.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn write_root(&mut self, root: &Value) -> Result<(), Trouble> {
        write_root(&self.dir, root)?;
        self.salt = salt_of(root);
        Ok(())
    }

    /// The full segments whose frames all come at or before the oldest checkpoint kept moved into the archive, each
    /// sealed in its chain, so opening the log from either checkpoint reads none of them; with `keep_checkpoint`, that
    /// checkpoint kept in the archive first, where it stands after them, unless one was kept less than a day before
    /// it. Whether any was moved.
    ///
    /// # Errors
    /// When a segment does not read, or the disk refuses.
    pub fn archive_old(&mut self, keep_checkpoint: bool) -> Result<bool, Trouble> {
        self.archive_segments(keep_checkpoint.then_some(DAY), Vec::new())
    }

    /// The full segments, each as what makes it ready for the archive reads it (`ready_segments`): all but the last,
    /// and none of a store that archives nothing more until it is opened again. What a thread may still be writing
    /// beside the newest of them is not waited for here: what reads or moves that segment waits (`settle`).
    #[must_use]
    pub fn full_segments(&self) -> Vec<Full> {
        if self.trust != Trust::Whole {
            return Vec::new();
        }
        self.segments
            .windows(2)
            .map(|pair| Full {
                first: pair[0].first,
                path: pair[0].path.clone(),
                frames: pair[1].first - pair[0].first,
            })
            .collect()
    }

    /// The full segments before the oldest checkpoint kept moved into the archive, as `archive_old` moves them; with a
    /// spacing, that checkpoint kept in the archive too when the newest the archive keeps is at least that much older.
    /// A segment among `ready` was made ready off the thread that holds the store, and any other is made ready here.
    /// Whether any was moved.
    ///
    /// # Errors
    /// When a segment does not read, or the disk refuses.
    pub fn archive_segments(&mut self, spacing: Option<i64>, mut ready: Vec<Ready>) -> Result<bool, Trouble> {
        if self.trust != Trust::Whole {
            return Ok(false);
        }
        let paths = files_of(&self.dir.join("checkpoints"), "ckp")?;
        let Some(oldest) = paths.first() else { return Ok(false) };
        let Some(n) = number_of(oldest) else { return Ok(false) };
        // A segment goes once the next begins after the checkpoint's last frame; the last is never moved.
        let count = self.segments.len();
        let moving = (0..count.saturating_sub(1)).take_while(|at| self.segments[at + 1].first <= n + 1).count();
        if moving == 0 {
            return Ok(false);
        }
        if self.archive.is_none() {
            self.archive = Some(Archive::create(&self.dir)?);
        }
        if let Some(spacing) = spacing {
            let time = if let Some(time) = self.times.get(&n) {
                Some(*time)
            } else {
                let time = time_of_checkpoint(oldest);
                if let Some(time) = time {
                    self.times.insert(n, time);
                }
                time
            };
            let archive = self.archive.as_mut().expect("an archive");
            let newest = archive.newest_checkpoint_time(&time_of_checkpoint)?;
            let due = match (newest, time) {
                (Some(newest), Some(time)) => time >= newest.saturating_add(spacing),
                _ => true,
            };
            if due {
                archive.keep_checkpoint(oldest, n, time)?;
            }
        }
        // One at a time, each out of the list once it is in the archive, so a refusal of the disk leaves the store as
        // its files are.
        for _ in 0..moving {
            let segment = self.segments[0].clone();
            self.settle(Some(segment.first));
            let frames = self.segments[1].first - segment.first;
            let made = ready.iter().position(|ready| {
                ready.path == segment.path && ready.record.first == segment.first && ready.record.frames == frames
            });
            let made = if let Some(at) = made {
                ready.swap_remove(at)
            } else {
                let full = Full { first: segment.first, path: segment.path.clone(), frames };
                ready_segment(&full, self.salt.as_deref())?
            };
            // What was not beside the segment when it was read is written now, unless it came meanwhile: it is the
            // same bytes, the segment being as it was.
            let (idx, find) = (segment.path.with_extension("idx"), segment.path.with_extension("find"));
            if let Some(index) = made.index.as_ref().filter(|_| !idx.exists()) {
                replace_file(&idx, index)?;
            }
            if let Some(finder) = made.finder.as_ref().filter(|_| !find.exists()) {
                replace_file(&find, finder)?;
            }
            let archive = self.archive.as_mut().expect("an archive");
            if let Err(err) = archive.take(made.record, &segment.path, &idx) {
                // A segment moved whose record the disk refused is read where it is, and sealed when the log is next
                // opened; nothing more is archived before then.
                self.trust = Trust::NotArchive;
                let moved = archive.dir().join(segment_name(segment.first));
                if moved.exists() && !segment.path.exists() {
                    self.segments[0].path = moved;
                }
                return Err(err);
            }
            self.segments.remove(0);
        }
        Ok(true)
    }

    /// The events of the archive's segments whose last event is older than `before` that `remove` says go, removed, as
    /// `prune` removes them with every key held and no day ended; with `only`, the segments that hold one of those
    /// events looked at again too. Whether any was.
    ///
    /// # Errors
    /// When a segment does not read, or the disk refuses.
    pub fn remove_old(
        &mut self,
        before: i64,
        only: Option<&[u64]>,
        remove: &mut dyn FnMut(&Value) -> bool,
    ) -> Result<bool, Trouble> {
        let salt = self.salt.clone();
        let Some(archive) = self.archive.as_mut().filter(|_| self.trust == Trust::Whole) else { return Ok(false) };
        if let Some(seqs) = only {
            archive.forgotten(&[], seqs, i64::MIN, &|_| true)?;
        }
        archive.prune(salt.as_deref(), before, i64::MIN, &|_| true, remove)
    }

    /// The events of the archive a retention removes, those `remove` says go of each segment whose last event is older
    /// than `before`, and that nothing it depends on changed for since it was looked at last: `holds` says whether a
    /// key is still held, and `now` whether a day ended. Whether any was.
    ///
    /// # Errors
    /// When a segment does not read, or the disk refuses.
    pub fn prune(
        &mut self,
        before: i64,
        now: i64,
        holds: &dyn Fn(&str) -> bool,
        remove: &mut dyn FnMut(&Value) -> bool,
    ) -> Result<bool, Trouble> {
        let salt = self.salt.clone();
        let Some(archive) = self.archive.as_mut().filter(|_| self.trust == Trust::Whole) else { return Ok(false) };
        archive.prune(salt.as_deref(), before, now, holds, remove)
    }

    /// Nothing more archived or removed from the archive by this store: what it holds of its archive may no longer be
    /// what is on the disk, after a panic as it changed it. Opening the log again reads it afresh.
    pub fn stop_archiving(&mut self) {
        if self.trust == Trust::Whole {
            self.trust = Trust::NotArchive;
        }
    }

    /// The segments of the archive that hold a value of these people, or one of these events, looked at again by the
    /// next retention: a forget's, once its keys are deleted.
    ///
    /// # Errors
    /// When the chain does not read, or the disk refuses.
    pub fn forgotten(
        &mut self,
        people: &[String],
        seqs: &[u64],
        now: i64,
        holds: &dyn Fn(&str) -> bool,
    ) -> Result<(), Trouble> {
        let Some(archive) = &mut self.archive else { return Ok(()) };
        archive.forgotten(people, seqs, now, holds)
    }

    /// The checkpoints of the archive that are older than the newest one older than `before` deleted: the state at an
    /// instant the log still holds the events of is worked out from that one or a later one.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn forget_old_checkpoints(&mut self, before: i64) -> Result<(), Trouble> {
        let Some(archive) = &mut self.archive else { return Ok(()) };
        archive.forget_checkpoints(before, &time_of_checkpoint)
    }

    /// The checkpoints a log may be read from, the newest first: those of `checkpoints/`, and then those of the archive,
    /// each by its file, read only when it is asked for.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn checkpoint_files(&self) -> Result<Vec<CheckpointFile>, Trouble> {
        let mut out: Vec<CheckpointFile> = files_of(&self.dir.join("checkpoints"), "ckp")?
            .into_iter()
            .rev()
            .filter_map(|path| {
                let n = number_of(&path)?;
                Some(CheckpointFile { n, time: self.times.get(&n).copied(), path })
            })
            .collect();
        if let Some(archive) = &self.archive {
            out.extend(archive.checkpoint_list()?.into_iter().rev().map(|one| CheckpointFile {
                n: one.n,
                time: one.time,
                path: one.path,
            }));
        }
        Ok(out)
    }

    /// The checkpoints a log may be read from, the newest first, each that reads, read whole.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn checkpoints(&self) -> Result<Vec<Checkpoint>, Trouble> {
        let mut out = Vec::new();
        for file in self.checkpoint_files()? {
            if let Some(checkpoint) = file.read()? {
                out.push(checkpoint);
            }
        }
        Ok(out)
    }

    /// A copy of the store in a folder that is not there: the root, the checkpoints, and the segments up to the last
    /// frame that reads, which a store that is written only appends to.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn copy_to(&self, to: &Path) -> Result<(), Trouble> {
        self.settle(None);
        copy_dir(&self.dir, to)
    }
}

/// A checkpoint of a log by its file: the last frame it is of, its time when it is known without reading it, and where
/// it is.
#[derive(Clone, Debug)]
pub struct CheckpointFile {
    /// The last frame it is of.
    pub n: u64,
    /// Its time, from its name or from when it was written or read.
    pub time: Option<i64>,
    /// Its file.
    pub path: PathBuf,
}

impl CheckpointFile {
    /// The last event it is of, from its head alone; none when it has none.
    #[must_use]
    pub fn seq(&self) -> Option<u64> {
        use std::io::Read as _;
        let mut head = [0u8; 20];
        File::open(&self.path).ok()?.read_exact(&mut head).ok()?;
        (head[..4] == CHECKPOINT).then(|| u64_at(&head, 12))
    }

    /// The checkpoint, read whole; none when it does not read.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn read(&self) -> Result<Option<Checkpoint>, Trouble> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err.into()),
        };
        Ok(one_frame(&bytes, CHECKPOINT, 16).map(|value| Checkpoint {
            n: u64_at(&bytes, 4),
            seq: u64_at(&bytes, 12),
            value,
        }))
    }

    /// Its time: from its name, or read from it.
    #[must_use]
    pub fn time(&self) -> Option<i64> {
        self.time.or_else(|| time_of_checkpoint(&self.path))
    }
}

// The time a checkpoint's file says, read whole.
fn time_of_checkpoint(path: &Path) -> Option<i64> {
    match one_frame(&fs::read(path).ok()?, CHECKPOINT, 16)?.field("time") {
        Some(Value::Int(time)) => Some(*time),
        _ => None,
    }
}

// The number a file of the store is named by, before its first dot.
fn number_of(path: &Path) -> Option<u64> {
    path.file_name()?.to_str()?.split('.').next()?.parse().ok()
}

// Why a copy is made again, or does not go on.
enum Copying {
    Again(String),
    Failed(Trouble),
}

impl From<io::Error> for Copying {
    fn from(err: io::Error) -> Copying {
        if err.kind() == io::ErrorKind::NotFound {
            Copying::Again(err.to_string())
        } else {
            Copying::Failed(err.into())
        }
    }
}

impl From<Trouble> for Copying {
    fn from(err: Trouble) -> Copying {
        Copying::Failed(err)
    }
}

/// A copy of the store in a folder that is not there, read from the disk as another process writes it: `segments/`
/// listed first, then the archive, and the copy held to the chain it copied, its archive ending where its first segment
/// begins and each archived file the one its last record seals; a copy that a write of the other process cut across is
/// made again.
///
/// # Errors
/// When the folder is there, the disk refuses, or the log changed under every copy.
pub fn copy_dir(from: &Path, to: &Path) -> Result<(), Trouble> {
    let mut why = String::new();
    for _ in 0..COPY_TRIES {
        fs::create_dir(to)?;
        match copy_once(from, to) {
            Ok(()) => return sync_copy(to),
            Err(Copying::Again(again)) => why = again,
            Err(Copying::Failed(err)) => {
                let _ = fs::remove_dir_all(to);
                return Err(err);
            }
        }
        fs::remove_dir_all(to)?;
    }
    damage(format!("{} changed under each of {COPY_TRIES} copies: {why}", from.display()))
}

fn copy_once(from: &Path, to: &Path) -> Result<(), Copying> {
    fs::create_dir(to.join("segments"))?;
    fs::create_dir(to.join("checkpoints"))?;
    let root_bytes = fs::read(from.join("root"))?;
    fs::write(to.join("root"), &root_bytes)?;
    let root = one_frame(&root_bytes, ROOT, 0);
    let salt = root.as_ref().and_then(salt_of);
    for path in files_of(&from.join("checkpoints"), "ckp")? {
        // One taken away meanwhile has a newer one beside it.
        copy_checkpoint(&path, &to.join("checkpoints").join(path.file_name().expect("a name")))?;
    }
    // The segments listed and read before the archive is: one archived meanwhile is found in the archive, by its record
    // or, its record not yet written, beside it; one read and then archived is in the chain read after, and its copy
    // in the archive is the one kept.
    let listed = segments_of(from)?;
    let mut read: Vec<(u64, Option<Bytes>)> = Vec::new();
    for (at, segment) in listed.iter().enumerate() {
        let bytes = match fs::read(&segment.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                read.push((segment.first, None));
                continue;
            }
            Err(err) => return Err(Copying::Failed(err.into())),
        };
        let mut bytes = bytes;
        let finder = if at + 1 == listed.len() {
            None
        } else {
            match fs::read(segment.path.with_extension("find")) {
                Ok(finder) => Some(finder),
                Err(err) if err.kind() == io::ErrorKind::NotFound => None,
                Err(err) => return Err(Copying::Failed(err.into())),
            }
        };
        let index = if at + 1 == listed.len() {
            // The last is copied up to the last frame that reads: what follows is a commit being written.
            let mut place = 12;
            while let Skimmed::Frame(_, next) = skim_frame(&bytes, place, salt.as_deref()) {
                place = next;
            }
            bytes.truncate(place.min(bytes.len()));
            None
        } else {
            // An index not there is made again from its segment by what reads it.
            match fs::read(segment.path.with_extension("idx")) {
                Ok(index) => Some(index),
                Err(err) if err.kind() == io::ErrorKind::NotFound => None,
                Err(err) => return Err(Copying::Failed(err.into())),
            }
        };
        read.push((segment.first, Some((bytes, index, finder))));
    }
    let archived = from.join("archive");
    let (mut end, mut moved) = if archived.is_dir() {
        copy_archive(&archived, &to.join("archive"))?
    } else {
        (1, std::collections::BTreeMap::new())
    };
    // The segments moved before their records, from the archive's end on, each where a segment listed began or before
    // the first listed: the copy's first opening seals them.
    let first_listed = read.iter().find(|(_, held)| held.is_some()).map(|(first, _)| *first);
    while first_listed.is_none_or(|listed| end < listed)
        && let Some(bytes) = moved.remove(&end)
    {
        let frames = count_frames(&bytes, salt.as_deref());
        if frames == 0 {
            return Err(Copying::Again(format!("the segment at frame {end} was moved as it was copied")));
        }
        fs::write(to.join("archive").join(segment_name(end)), &bytes)?;
        if let Ok(index) = fs::read(archived.join(segment_name(end)).with_extension("idx")) {
            fs::write(to.join("archive").join(segment_name(end)).with_extension("idx"), index)?;
        }
        end += frames;
    }
    // The segments listed from where the archive ends: each one read, and the first beginning there.
    let mut next = None;
    for (first, held) in read {
        if first < end {
            continue;
        }
        let Some((bytes, index, finder)) = held else {
            return Err(Copying::Again(format!("the segment at frame {first} went as it was copied")));
        };
        if next.is_none() && first != end {
            return Err(Copying::Again(format!("the archive ends at frame {end}, and the segments begin at {first}")));
        }
        next = Some(first);
        let name = segment_name(first);
        fs::write(to.join("segments").join(&name), &bytes)?;
        if let Some(index) = index {
            fs::write(to.join("segments").join(&name).with_extension("idx"), index)?;
        }
        if let Some(finder) = finder {
            fs::write(to.join("segments").join(&name).with_extension("find"), finder)?;
        }
    }
    if next.is_none() {
        return Err(Copying::Again("every segment was archived as it was copied".into()));
    }
    Ok(())
}

// A segment's bytes, as they were read, and its index's and its finder's, when it has them.
type Bytes = (Vec<u8>, Option<Vec<u8>>, Option<Vec<u8>>);

// A file copied, unless it was taken away.
fn copy_if_there(from: &Path, to: &Path) -> Result<(), Copying> {
    match fs::copy(from, to) {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(Copying::Failed(err.into())),
    }
}

// A checkpoint copied, unless it was taken away. One taken away as it was copied may have given a part of its room
// back by then (`disk::remove_in_pieces`), and its name went before any of it did: a copy of one whose name is gone
// is not kept. No test makes the two meet: nothing says when the thread that gives the room back runs.
fn copy_checkpoint(from: &Path, to: &Path) -> Result<(), Copying> {
    copy_if_there(from, to)?;
    if !from.exists() {
        match fs::remove_file(to) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(Copying::Failed(err.into())),
            _ => {}
        }
    }
    Ok(())
}

// The archive copied, its chain first and then its files, each segment's held to the chain's last record of it: one
// changed or deleted after the chain was read makes the copy again. Where the chain copied ends, and the segments beside
// it that no record of it seals, moved before their records were written.
fn copy_archive(archived: &Path, to: &Path) -> Result<(u64, std::collections::BTreeMap<u64, Vec<u8>>), Copying> {
    fs::create_dir(to)?;
    let chain = match fs::read(archived.join("chain")) {
        Ok(chain) => chain,
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(Copying::Failed(err.into())),
    };
    let whole = chain.len().saturating_sub(4) / 144;
    let chain = &chain[..(4 + whole * 144).min(chain.len())];
    fs::write(to.join("chain"), chain)?;
    // The last record of each segment: its length and hash, and where the archive ends.
    let mut latest: std::collections::BTreeMap<u64, (u64, [u8; 32])> = std::collections::BTreeMap::new();
    let mut end = 1;
    for record in chain.get(4..).unwrap_or_default().chunks_exact(144) {
        let first = u64_at(record, 8);
        let mut hash = [0; 32];
        hash.copy_from_slice(&record[80..112]);
        latest.insert(first, (u64_at(record, 72), hash));
        if record[0] == 1 {
            end = first + u64_at(record, 16);
        }
    }
    let mut moved = std::collections::BTreeMap::new();
    let mut copied = std::collections::BTreeSet::new();
    for entry in fs::read_dir(archived)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()).map(str::to_string) else { continue };
        let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or_default();
        if name == "chain" || ext.eq_ignore_ascii_case("tmp") || !path.is_file() {
            continue;
        }
        match (ext, number_of(&path)) {
            ("seg", Some(first)) => match latest.get(&first) {
                // Deleted by its record, and not yet from the disk.
                Some((0, _)) => {}
                Some((bytes, hash)) => {
                    let held = fs::read(&path)?;
                    if held.len() as u64 != *bytes || sha256(&held) != *hash {
                        return Err(Copying::Again(format!("{} changed as it was copied", path.display())));
                    }
                    fs::write(to.join(&name), &held)?;
                    copied.insert(first);
                }
                None => {
                    moved.insert(first, fs::read(&path)?);
                }
            },
            // The index and the finder of a segment the chain holds; one of a segment moved is copied with it.
            ("idx" | "find", Some(first)) => {
                if latest.get(&first).is_some_and(|(bytes, _)| *bytes > 0) {
                    copy_if_there(&path, &to.join(&name))?;
                }
            }
            // A checkpoint the archive keeps, which goes as one of `checkpoints/` does.
            ("ckp", _) => copy_checkpoint(&path, &to.join(&name))?,
            _ => copy_if_there(&path, &to.join(&name))?,
        }
    }
    if let Some((first, _)) = latest.iter().find(|(first, (bytes, _))| *bytes > 0 && !copied.contains(*first)) {
        return Err(Copying::Again(format!("the archive's segment at frame {first} went as it was copied")));
    }
    Ok((end, moved))
}

// How many frames a segment holds, each skimmed; none when it is not one whole.
fn count_frames(bytes: &[u8], salt: Option<&[u8]>) -> u64 {
    let mut frames = 0;
    let mut place = 12;
    while place < bytes.len() {
        let Skimmed::Frame(_, next) = skim_frame(bytes, place, salt) else { return 0 };
        frames += 1;
        place = next;
    }
    frames
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut hash = skelpy_core::hash::Sha256::new();
    hash.update(bytes);
    hash.finish()
}

// Each file of a copy made durable, and each folder.
fn sync_copy(to: &Path) -> Result<(), Trouble> {
    for dir in [to.join("segments"), to.join("checkpoints"), to.join("archive"), to.to_path_buf()] {
        if !dir.is_dir() {
            continue;
        }
        for entry in fs::read_dir(&dir)? {
            let path = entry?.path();
            if path.is_file() {
                // A file is made durable through a handle that may write it, which Windows asks for.
                OpenOptions::new().write(true).open(&path)?.sync_all()?;
            }
        }
        sync_dir(&dir)?;
    }
    Ok(())
}

// Where opening reads from: the last checkpoint that reads, and the frame after which frames are read.
fn starting(dir: &Path, reading: Reading) -> Result<(Option<Checkpoint>, u64), Trouble> {
    Ok(match reading {
        Reading::FromCheckpoint | Reading::Peek => {
            let checkpoint = last_checkpoint(dir)?;
            let from = checkpoint.as_ref().map_or(0, |checkpoint| checkpoint.n);
            (checkpoint, from)
        }
        Reading::After(n) => (None, n),
        Reading::Whole | Reading::Look => (None, 0),
    })
}

// The archive of a store, held to what its root seals of it. Opened to be written, only the end of its chain is read,
// and what a stop left half done is finished; only looked at, its chain is read whole and its links checked, and what a
// stop left half done is finished in memory.
fn open_archive(dir: &Path, root: &Value, reading: Reading, salt: Option<&[u8]>) -> Result<Option<Archive>, Trouble> {
    if reading.looks() {
        let anchor = anchor_of(root)?;
        let Some(mut archive) = Archive::read(dir)? else {
            if anchor.is_some() {
                return damage(format!("the root of {} seals an archive that is not there", dir.display()));
            }
            return Ok(None);
        };
        archive.check_anchor(root)?;
        archive.look_finish(salt)?;
        return Ok(Some(archive));
    }
    let Some(mut archive) = Archive::open(dir, root)? else { return Ok(None) };
    archive.trim()?;
    archive.finish(salt)?;
    archive.sweep()?;
    archive.seal_moved(salt)?;
    Ok(Some(archive))
}

// The frames of the archive after one, in order: when the archive ends at or before it, none of it is read; a segment
// whose frames all come at or before it is not read, and one it falls inside is read from it, which a segment events
// were removed from cannot be, since its frames are no longer where they were counted. Of a log only looked at, each
// file is held to its record as it is read. How many bytes the frames take.
fn archived_frames(
    archive: &Archive,
    from: u64,
    salt: Option<&[u8]>,
    verify: bool,
    frames: &mut Vec<Value>,
) -> Result<u64, Trouble> {
    let mut grown = 0;
    if from + 1 >= archive.end() && !verify {
        return Ok(grown);
    }
    for segment in archive.all()? {
        if segment.first + segment.frames <= from + 1 && !verify {
            continue;
        }
        let Some(path) = &segment.path else {
            if verify {
                check_file(archive.dir(), segment, None)?;
            }
            continue;
        };
        if segment.removed && from >= segment.first {
            return damage(format!(
                "the log is read from frame {from}, inside the archive's segment at frame {}, whose events were removed",
                segment.first
            ));
        }
        let bytes = fs::read(path).map_err(|err| {
            Trouble::Damage(format!("{} is not there, and the archive holds it: {err}", path.display()))
        })?;
        if verify {
            check_file(archive.dir(), segment, Some(&bytes))?;
        }
        if !is_segment(&bytes, segment.first) {
            return damage(format!("{} is not a segment", path.display()));
        }
        let mut place = 12;
        let mut n = segment.first;
        while place < bytes.len() {
            let Found::Frame(value, next) = read_frame(&bytes, place, salt) else {
                return damage(format!("unreadable log record at byte {place} of {}", path.display()));
            };
            if n > from {
                frames.push(value);
                grown += (next - place) as u64;
            }
            n += 1;
            place = next;
        }
    }
    Ok(grown)
}

pub(super) fn write_root(dir: &Path, root: &Value) -> io::Result<()> {
    let mut bytes = ROOT.to_vec();
    bytes.extend_from_slice(&framed(root, None));
    replace_file(&dir.join("root"), &bytes)
}

// The frame at a place of a segment's file that is open, read alone: its length, then its bytes and its sum; none when
// it is not one, or the file ends before it does.
fn frame_in(file: &File, place: u64, salt: Option<&[u8]>) -> Result<Option<Value>, Trouble> {
    // Whether the file held the bytes asked for: one that ends before them holds no frame there.
    let read = |at: u64, bytes: &mut [u8]| match disk::read_at(file, at, bytes) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(err) => Err(err),
    };
    let mut length = [0u8; 4];
    if !read(place, &mut length)? {
        return Ok(None);
    }
    let size = frame_length(&length, 0).unwrap_or(0);
    // A place that is not a frame's may say any length, and room is not made for one its file does not hold.
    if size > LONG_FRAME && place + 8 + size as u64 > file.metadata()?.len() {
        return Ok(None);
    }
    let mut bytes = vec![0u8; 8 + size];
    bytes[..4].copy_from_slice(&length);
    if !read(place + 4, &mut bytes[4..])? {
        return Ok(None);
    }
    Ok(match read_frame(&bytes, 0, salt) {
        Found::Frame(value, _) => Some(value),
        _ => None,
    })
}

// A frame longer than this is held to the length of its file before it is read.
const LONG_FRAME: usize = 64 << 10;

// Where an index says an event is.
#[derive(Debug, PartialEq, Eq)]
enum Place {
    // In a segment before: every event of the index comes after it, or it holds none.
    Before,
    // At this place of the segment.
    At(u64),
    // Nowhere, though it is not before the first: the event was removed from the segment, or comes after its last.
    Absent,
}

// Where an index that was read whole says an event is.
fn place_among(index: &[(u64, u64)], seq: u64) -> Place {
    match index.binary_search_by_key(&seq, |(held, _)| *held) {
        Ok(found) => Place::At(index[found].1),
        Err(0) => Place::Before,
        Err(_) => Place::Absent,
    }
}

// Where the file of an index says an event is, by the few of its entries that tell: the first, the one as many after
// it as the event is after the first event, which is the event's wherever none was removed before it, and otherwise
// those a search between the two looks at.
fn place_in(path: &Path, seq: u64) -> Result<Place, Trouble> {
    let file = File::open(path)?;
    let length = file.metadata()?.len();
    if length % 16 != 0 {
        return damage(format!("{} is not an index", path.display()));
    }
    let entry = |at: u64| -> io::Result<(u64, u64)> {
        let mut pair = [0u8; 16];
        disk::read_at(&file, at * 16, &mut pair)?;
        Ok((u64_at(&pair, 0), u64_at(&pair, 8)))
    };
    if length == 0 {
        return Ok(Place::Before);
    }
    let (first, place) = entry(0)?;
    if seq <= first {
        return Ok(if seq == first { Place::At(place) } else { Place::Before });
    }
    let mut high = (seq - first).min(length / 16 - 1);
    let (held, place) = entry(high)?;
    if held <= seq {
        return Ok(if held == seq { Place::At(place) } else { Place::Absent });
    }
    // Events were removed before it: it is after the first entry and before this one, if it is there.
    let mut low = 1;
    while low < high {
        let middle = low + (high - low) / 2;
        let (held, place) = entry(middle)?;
        match held.cmp(&seq) {
            std::cmp::Ordering::Equal => return Ok(Place::At(place)),
            std::cmp::Ordering::Less => low = middle + 1,
            std::cmp::Ordering::Greater => high = middle,
        }
    }
    Ok(Place::Absent)
}

// The index of a segment, made from its frames.
fn make_index_of(path: &Path, salt: Option<&[u8]>) -> Result<Vec<(u64, u64)>, Trouble> {
    index_in(&fs::read(path)?, path, salt)
}

// The index of a segment, from its bytes.
fn index_in(bytes: &[u8], path: &Path, salt: Option<&[u8]>) -> Result<Vec<(u64, u64)>, Trouble> {
    let mut index = Vec::new();
    let mut place = 12;
    while place < bytes.len() {
        let Skimmed::Frame(seq, next) = skim_frame(bytes, place, salt) else {
            return damage(format!("unreadable log record at byte {place} of {}", path.display()));
        };
        if let Some(seq) = seq {
            index.push((seq, place as u64));
        }
        place = next;
    }
    Ok(index)
}

// The finder of a segment, made from its events.
fn make_finder_of(path: &Path, first: u64, salt: Option<&[u8]>) -> Result<Vec<u8>, Trouble> {
    finder_in(&fs::read(path)?, path, first, salt)
}

// The finder of a segment, from its bytes.
fn finder_in(bytes: &[u8], path: &Path, first: u64, salt: Option<&[u8]>) -> Result<Vec<u8>, Trouble> {
    let mut entries = Vec::new();
    let mut place = 12;
    while place < bytes.len() {
        let Found::Frame(value, next) = read_frame(bytes, place, salt) else {
            return damage(format!("unreadable log record at byte {place} of {}", path.display()));
        };
        if let Some(seq) = seq_of(&value) {
            entries.extend(terms_of(&value).into_iter().map(|hash| (hash, seq)));
        }
        place = next;
    }
    Ok(finder_bytes(first, entries))
}

fn index_bytes(index: &[(u64, u64)]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(index.len() * 16);
    for (seq, place) in index {
        bytes.extend_from_slice(&seq.to_le_bytes());
        bytes.extend_from_slice(&place.to_le_bytes());
    }
    bytes
}

fn read_index(path: &Path) -> Result<Vec<(u64, u64)>, Trouble> {
    let bytes = fs::read(path)?;
    if bytes.len() % 16 != 0 {
        return damage(format!("{} is not an index", path.display()));
    }
    Ok(bytes.chunks(16).map(|pair| (u64_at(pair, 0), u64_at(pair, 8))).collect())
}

// The bytes a segment begins with: its magic and the number of its first frame.
const HEAD: u64 = 12;

/// Whether bytes begin as the segment whose first frame has this number does, of this build or of one before.
pub(super) fn is_segment(bytes: &[u8], first: u64) -> bool {
    bytes.len() >= 12
        && (bytes.starts_with(&SEGMENT) || bytes.starts_with(&SEGMENT_BEFORE))
        && u64_at(bytes, 4) == first
}

// The file of the last segment, to be written where its frames end: a segment may be longer than its frames, made so
// ahead of them, so nothing is appended to it.
fn writable(path: &Path, end: u64) -> io::Result<File> {
    let mut file = OpenOptions::new().write(true).open(path)?;
    file.seek(SeekFrom::Start(end))?;
    Ok(file)
}

fn segment_head(first: u64) -> Vec<u8> {
    let mut head = SEGMENT.to_vec();
    head.extend_from_slice(&first.to_le_bytes());
    head
}

// The first segment of a store, with nothing in it yet.
fn first_segment(dir: &Path) -> Result<Segment, Trouble> {
    let path = dir.join("segments").join(segment_name(1));
    replace_file(&path, &segment_head(1))?;
    Ok(Segment { first: 1, path, len: HEAD })
}

// Whether a folder may be made a store: it is not there, or holds only what a stop left of a store begun, whose root was
// not written, and no frame.
fn unbegun(dir: &Path) -> Result<(), Trouble> {
    let entries = match fs::read_dir(dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
        entries => entries?,
    };
    for entry in entries {
        let path = entry?.path();
        let begun = match path.file_name().and_then(|name| name.to_str()) {
            Some("lock" | "holder" | "handing" | "keys" | "root.tmp") => true,
            Some("checkpoints") => files_of(&path, "ckp")?.is_empty(),
            Some("segments") => segments_of(dir)?
                .iter()
                .all(|one| one.first == 1 && fs::metadata(&one.path).is_ok_and(|meta| meta.len() <= HEAD)),
            Some("root") => return damage(format!("{} is a log already", dir.display())),
            _ => false,
        };
        if !begun {
            return damage(format!("{} has no root, and holds {}: it is no log", dir.display(), path.display()));
        }
    }
    Ok(())
}

// The segments of a store but one a build before format 6 had begun when it stopped, shorter than its head, which holds no
// frame: it is taken away, but from a log only looked at, and the one before it is the last.
fn begun_segments(dir: &Path, looks: bool) -> Result<Vec<Segment>, Trouble> {
    let mut segments = segments_of(dir)?;
    if let Some(last) = segments.last()
        && fs::metadata(&last.path)?.len() < HEAD
    {
        if !looks {
            disk::remove(&last.path)?;
            sync_dir(&dir.join("segments"))?;
        }
        segments.pop();
    }
    Ok(segments)
}

// The segments of a store, in the order of their first frames.
fn segments_of(dir: &Path) -> Result<Vec<Segment>, Trouble> {
    let mut segments = Vec::new();
    for entry in fs::read_dir(dir.join("segments"))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "seg")
            && let Some(first) = path.file_stem().and_then(|stem| stem.to_str()?.parse::<u64>().ok())
        {
            segments.push(Segment { first, path, len: 0 });
        }
    }
    segments.sort_by_key(|segment| segment.first);
    Ok(segments)
}

// The files of a folder whose names end so, in the order of their names, which for the checkpoints of a store, `ckp`,
// is the oldest first; none when the folder is not there, as after a copy by a tool that leaves out empty folders.
fn files_of(dir: &Path, ending: &str) -> Result<Vec<PathBuf>, Trouble> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let held = match fs::read_dir(dir) {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(paths),
        held => held?,
    };
    for entry in held {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == ending) {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

// The last checkpoint that reads; one that does not is passed over, since none is ever needed to be right.
fn last_checkpoint(dir: &Path) -> Result<Option<Checkpoint>, Trouble> {
    for path in files_of(&dir.join("checkpoints"), "ckp")?.into_iter().rev() {
        let bytes = fs::read(&path)?;
        if let Some(value) = one_frame(&bytes, CHECKPOINT, 16) {
            return Ok(Some(Checkpoint { n: u64_at(&bytes, 4), seq: u64_at(&bytes, 12), value }));
        }
    }
    Ok(None)
}

// How many frames the bytes after a place look to hold, each by its length, however far it can be followed.
fn tail_frames(bytes: &[u8], from: usize) -> usize {
    let mut frames = 0;
    let mut at = from;
    while at < bytes.len() {
        frames += 1;
        if bytes.len() - at < 8 {
            break;
        }
        let length = frame_length(bytes, at).unwrap_or(0);
        let next = at.saturating_add(8).saturating_add(length);
        if next > bytes.len() || next <= at {
            break;
        }
        at = next;
    }
    frames
}

#[cfg(test)]
mod tests {
    use super::{Beside, Place, Reading, Store, Trouble, damage, index_bytes, looked_again, place_among, place_in};
    use skelpy_core::log::event::record;
    use skelpy_core::value::Value;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("skelpy-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn root() -> Value {
        record(vec![("k", Value::text("skelpy-log")), ("format", Value::Int(4))])
    }

    // What only looks at a log reads it again when it finds damage, twice, since a server may have been writing what
    // it read; what opens a log to write it holds its lock, and says damage at once. A disk that refuses is said at
    // once by both.
    #[test]
    fn what_looks_at_a_log_reads_it_again_before_it_says_damage() {
        let read = |reading: Reading, damaged: usize| {
            let mut reads = 0;
            let opened = looked_again(reading, || {
                reads += 1;
                if reads <= damaged { damage("a place that does not read") } else { Ok(reads) }
            });
            (opened.ok(), reads)
        };
        for looks in [Reading::Look, Reading::Peek] {
            assert_eq!(read(looks, 0), (Some(1), 1));
            assert_eq!(read(looks, 2), (Some(3), 3));
            assert_eq!(read(looks, 3), (None, 3));
        }
        for writes in [Reading::FromCheckpoint, Reading::After(4), Reading::Whole] {
            assert_eq!(read(writes, 0), (Some(1), 1));
            assert_eq!(read(writes, 1), (None, 1));
        }
        let mut reads = 0;
        let refused: Result<(), Trouble> = looked_again(Reading::Look, || {
            reads += 1;
            Err(std::io::Error::other("the disk refuses").into())
        });
        assert!(matches!(refused, Err(Trouble::Io(_))) && reads == 1);
    }

    // The index of a segment read at the place of an event says what it says read whole, of every event from before
    // its first to after its last, whichever events were removed from the segment; one that holds nothing says every
    // event is before it, and one that is not an index is said.
    #[test]
    fn an_index_read_at_the_place_of_an_event_says_what_it_says_read_whole() {
        type Kept = fn(u64) -> bool;
        let dir = scratch("place");
        std::fs::create_dir_all(&dir).expect("a folder");
        let path = dir.join("0000000000000100.idx");
        let kept: [(&str, Kept); 7] = [
            ("each", |_| true),
            ("every other", |seq| seq % 2 == 0),
            ("none of the first", |seq| seq >= 230),
            ("none of the last", |seq| seq < 170),
            ("the first and the last", |seq| seq == 100 || seq == 399),
            ("one", |seq| seq == 250),
            ("runs", |seq| seq % 50 < 9 || seq % 7 == 3),
        ];
        for (which, keeps) in kept {
            let index: Vec<(u64, u64)> = (100..400).filter(|seq| keeps(*seq)).map(|seq| (seq, seq * 7)).collect();
            std::fs::write(&path, index_bytes(&index)).expect("an index");
            for seq in 95..405 {
                assert_eq!(place_in(&path, seq).expect("it reads"), place_among(&index, seq), "{which}: event {seq}");
            }
        }
        std::fs::write(&path, []).expect("an index of nothing");
        assert_eq!(place_in(&path, 100).expect("it reads"), Place::Before);
        std::fs::write(&path, [0u8; 40]).expect("what is not an index");
        assert!(matches!(place_in(&path, 100), Err(Trouble::Damage(_))));
        std::fs::remove_file(&path).expect("a removal");
        assert!(matches!(place_in(&path, 100), Err(Trouble::Io(_))));
    }

    // The thread that writes what is beside a segment that became full is said to be of that segment, the last full
    // one, each time. And what the store holds of the segment begun, where its events are and what finds them, has
    // room from the first for as much as it held of the full one, which the thread was given.
    #[test]
    fn the_thread_that_writes_beside_a_full_segment_is_said_to_be_of_that_segment() {
        let dir = scratch("beside-whose");
        let mut store = Store::create(&dir.join("app.sky.log"), &root()).expect("a store").with_segment_bytes(900);
        store.write_beside_off();
        let mut seq = 0;
        for full in 1..=2 {
            let mut held = (0, 0);
            while store.segments.len() == full {
                held = (store.index.len(), store.finds.len());
                seq += 1;
                let event = record(vec![
                    ("seq", Value::Int(seq)),
                    ("name", Value::text("bump")),
                    ("caller", Value::text(format!("caller-{seq}").as_str())),
                ]);
                store.append(&[event]).expect("appended");
                store.sync().expect("on disk");
            }
            let beside = store.beside.lock().expect("no thread panicked");
            assert_eq!((beside.first, beside.writing.is_some()), (store.segments[full - 1].first, true));
            assert!(held.0 > 8 && held.1 > 8, "{held:?} held of a full segment");
            assert!(store.index.capacity() >= held.0 && store.finds.capacity() >= held.1, "room for {held:?}");
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // What a thread writes beside a segment is waited for by what asks of that segment, and by what asks of them all;
    // what asks of another segment goes on while it writes. The thread here is held until it is told to go, and is
    // then some time at it. One that was waited for wrongly would go by itself after a while, and the test says so.
    #[test]
    fn what_is_written_beside_a_segment_is_waited_for_by_what_asks_of_that_segment() {
        let dir = scratch("beside-waited");
        let store = Store::create(&dir.join("app.sky.log"), &root()).expect("a store");
        for all in [false, true] {
            let (go, held) = std::sync::mpsc::channel::<()>();
            let done = Arc::new(AtomicBool::new(false));
            let writing = std::thread::spawn({
                let done = Arc::clone(&done);
                move || {
                    let _ = held.recv_timeout(Duration::from_secs(10));
                    std::thread::sleep(Duration::from_millis(50));
                    done.store(true, Ordering::SeqCst);
                }
            });
            *store.beside.lock().expect("no thread panicked") = Beside { first: 4, writing: Some(writing) };
            store.settle(Some(1));
            assert!(!done.load(Ordering::SeqCst), "what is beside another segment was waited for");
            go.send(()).expect("the thread waits");
            store.settle(if all { None } else { Some(4) });
            assert!(done.load(Ordering::SeqCst), "what is beside the segment was not waited for, of them all: {all}");
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
