//! The store of the log ([design](../../../../docs/design/storage.md#the-store-of-the-rust-build)): a folder that holds
//! the root, the frames after it in segments with an index of their events, and the checkpoints. A commit appends its
//! frames to the last segment, and is on disk when `sync` returns; a forget writes again only the segments it changes.
//!
//! What it `expect`s is its own: a store always has a segment, and a value of the log always has bytes.
#![allow(clippy::missing_panics_doc)]

use super::archive::Archive;
use crate::disk::{replace_file, sync_dir};
use skelpy_core::log::frame::{
    Found, Skimmed, frame_into, frame_kind, read_frame, read_value_frame, salt_of, skim_frame,
};
use skelpy_core::value::Value;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

/// The first bytes of the root's file.
pub const ROOT: [u8; 4] = *b"SKR1";
/// The first bytes of a segment.
pub const SEGMENT: [u8; 4] = *b"SKS1";
/// The first bytes of a checkpoint.
pub const CHECKPOINT: [u8; 4] = *b"SKC1";
/// How many bytes a segment takes before the next is begun.
pub const SEGMENT_BYTES: u64 = 64 << 20;
/// How many checkpoints are kept.
const KEPT: usize = 2;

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

/// What a crash cut from the end of the log, which no commit had answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cut {
    /// The bytes cut.
    pub bytes: u64,
    /// The frames they looked to hold, each by its length, however far it could be followed.
    pub frames: u64,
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
    /// What a crash cut from the end.
    pub cut: Option<Cut>,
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
    // The file of the last segment, and the number of the frame it takes next.
    last: File,
    next: u64,
    // The events of the last segment, each its `seq` and the place of its frame.
    index: Vec<(u64, u64)>,
    // How many bytes a segment takes before the next is begun.
    segment_bytes: u64,
    // The segments moved out of `segments/`, sealed in their chain.
    archive: Option<Archive>,
    // The time of each checkpoint of the archive, read once.
    archived_times: std::collections::HashMap<PathBuf, i64>,
}

fn segment_name(first: u64) -> String {
    format!("{first:016}.seg")
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut eight = [0; 8];
    eight.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(eight)
}

// The bytes of a frame of a value, summed with the salt.
fn framed(value: &Value, salt: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    frame_into(value, salt, &mut out).expect("a value of the log has bytes");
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

impl Store {
    /// A new store in a folder that is not there, with its root.
    ///
    /// # Errors
    /// When the folder is there, or the disk refuses.
    pub fn create(dir: &Path, root: &Value) -> Result<Store, Trouble> {
        fs::create_dir(dir)?;
        fs::create_dir(dir.join("segments"))?;
        fs::create_dir(dir.join("checkpoints"))?;
        write_root(dir, root)?;
        let path = dir.join("segments").join(segment_name(1));
        let mut last = File::create(&path)?;
        last.write_all(&SEGMENT)?;
        last.write_all(&1u64.to_le_bytes())?;
        last.sync_all()?;
        sync_dir(&dir.join("segments"))?;
        sync_dir(dir)?;
        let segments = vec![Segment { first: 1, path, len: 12 }];
        Ok(Store {
            dir: dir.to_path_buf(),
            salt: salt_of(root),
            segments,
            last,
            next: 1,
            index: Vec::new(),
            segment_bytes: SEGMENT_BYTES,
            archive: None,
            archived_times: std::collections::HashMap::new(),
        })
    }

    /// A store opened: its root, its last checkpoint that reads, and the frames after it, or every frame after the root. A frame cut short at the end
    /// of the last segment is a write a crash cut, which no commit answered, and is cut away.
    ///
    /// # Errors
    /// When what is on the disk is damaged, or the disk refuses.
    pub fn open(dir: &Path, reading: Reading) -> Result<(Store, Opened), Trouble> {
        let Some(root) = one_frame(&fs::read(dir.join("root"))?, ROOT, 0) else {
            return damage(format!("the root of {} is unreadable", dir.display()));
        };
        let salt = salt_of(&root);
        let (checkpoint, from) = starting(dir, reading)?;
        let archive = open_archive(dir, &root, reading, salt.as_deref())?;
        let mut segments = segments_of(dir)?;
        if segments.is_empty() {
            return damage(format!("{} has no segment", dir.display()));
        }
        let mut frames = Vec::new();
        if let Some(archive) = &archive {
            archived_frames(archive, from, salt.as_deref(), &mut frames)?;
        }
        let mut index = Vec::new();
        let mut cut = None;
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
            if !bytes.starts_with(&SEGMENT) || bytes.len() < 12 || u64_at(&bytes, 4) != segment.first {
                return damage(format!("{} is not a segment", segment.path.display()));
            }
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
                    }
                    n += 1;
                    place = next;
                    continue;
                }
                match read_frame(&bytes, place, salt.as_deref()) {
                    Found::Frame(value, next) => {
                        if last && let Some(seq) = seq_of(&value) {
                            index.push((seq, place as u64));
                        }
                        if n > from {
                            frames.push(value);
                        }
                        n += 1;
                        place = next;
                    }
                    found => {
                        if place == bytes.len() {
                            break;
                        }
                        let later = (place + 1..bytes.len().saturating_sub(7))
                            .any(|j| matches!(read_frame(&bytes, j, salt.as_deref()), Found::Frame(..)));
                        if (found == Found::Not && later) || !last {
                            return damage(format!(
                                "unreadable log record at byte {place} of {}",
                                segment.path.display()
                            ));
                        }
                        // The end of the last segment, cut by a crash: cut away, so the next commit follows the last
                        // that was whole.
                        cut = Some(Cut { bytes: (bytes.len() - place) as u64, frames: tail_frames(&bytes, place) });
                        if reading != Reading::Look {
                            let file = OpenOptions::new().write(true).open(&segment.path)?;
                            file.set_len(place as u64)?;
                            file.sync_all()?;
                        }
                        break;
                    }
                }
            }
            segment.len = place as u64;
            expected = n;
        }
        let path = segments.last().expect("a segment").path.clone();
        let last = OpenOptions::new().append(true).open(&path)?;
        let store = Store {
            dir: dir.to_path_buf(),
            salt,
            segments,
            last,
            next: expected,
            index,
            segment_bytes: SEGMENT_BYTES,
            archive,
            archived_times: std::collections::HashMap::new(),
        };
        Ok((store, Opened { root, checkpoint, frames, cut }))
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

    /// Frames appended to the last segment, one write, which is on disk when `sync` returns: the frames of a commit,
    /// or of the commits of a turn, which share it.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn append(&mut self, values: &[Value]) -> Result<(), Trouble> {
        if self.segments.last().expect("a segment").len >= self.segment_bytes {
            self.begin_segment()?;
        }
        let segment = self.segments.last_mut().expect("a segment");
        let mut bytes = Vec::new();
        for value in values {
            if let Some(seq) = seq_of(value) {
                self.index.push((seq, segment.len + bytes.len() as u64));
            }
            frame_into(value, self.salt.as_deref(), &mut bytes).expect("a value of the log has bytes");
        }
        self.last.write_all(&bytes)?;
        segment.len += bytes.len() as u64;
        self.next += values.len() as u64;
        Ok(())
    }

    /// What was appended, on disk.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn sync(&mut self) -> Result<(), Trouble> {
        self.last.sync_data()?;
        Ok(())
    }

    // The last segment full: its index written, and a new one begun with the next frame.
    fn begin_segment(&mut self) -> Result<(), Trouble> {
        self.last.sync_all()?;
        let full = self.segments.last().expect("a segment");
        replace_file(&full.path.with_extension("idx"), &index_bytes(&self.index))?;
        let path = self.dir.join("segments").join(segment_name(self.next));
        let mut last = File::create(&path)?;
        last.write_all(&SEGMENT)?;
        last.write_all(&self.next.to_le_bytes())?;
        last.sync_all()?;
        sync_dir(&self.dir.join("segments"))?;
        self.last = OpenOptions::new().append(true).open(&path)?;
        self.segments.push(Segment { first: self.next, path, len: 12 });
        self.index.clear();
        Ok(())
    }

    /// The event of this number, read from its segment at the place its index says, and only its bytes. The index of a
    /// full segment that is not there, or does not say where the event is, as when a process stopped between a forget's
    /// segment and its index, is made again from the segment.
    ///
    /// # Errors
    /// When its segment does not read.
    pub fn event(&self, seq: u64) -> Result<Option<Value>, Trouble> {
        let count = self.segments.len();
        for at in (0..count).rev() {
            let segment = &self.segments[at];
            let last = at + 1 == count;
            let index = if last { self.index.clone() } else { self.index_of(segment)? };
            // The events of a segment come after those of the segments before it: the first that begins at or before
            // the event is the one that holds it, if any does.
            if index.first().is_none_or(|(first, _)| *first > seq) {
                continue;
            }
            if let Some(value) = self.at_index(segment, &index, seq)? {
                return Ok(Some(value));
            }
            if last {
                return if index.last().is_some_and(|(held, _)| *held >= seq) {
                    damage(format!("the event {seq} is not where its index says"))
                } else {
                    Ok(None)
                };
            }
            let index = self.make_index(segment)?;
            return self.at_index(segment, &index, seq);
        }
        // An event older than every segment is in the archive, if it is still kept.
        for archived in self.archived_segments().into_iter().rev() {
            let index = self.index_of(&archived)?;
            if index.first().is_none_or(|(first, _)| *first > seq) {
                continue;
            }
            return self.at_index(&archived, &index, seq);
        }
        Ok(None)
    }

    // The segments of the archive that have a file, as segments to read.
    fn archived_segments(&self) -> Vec<Segment> {
        self.archive.as_ref().map_or_else(Vec::new, |archive| {
            archive
                .segments()
                .into_iter()
                .filter_map(|one| one.path.map(|path| Segment { first: one.first, path, len: u64::MAX }))
                .collect()
        })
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
        self.archive.as_ref().map_or(0, |archive| archive.segments().iter().map(|one| one.last_seq).max().unwrap_or(0))
    }

    // The event of a number at the place an index says, when it is there.
    fn at_index(&self, segment: &Segment, index: &[(u64, u64)], seq: u64) -> Result<Option<Value>, Trouble> {
        let Ok(found) = index.binary_search_by_key(&seq, |(seq, _)| *seq) else { return Ok(None) };
        Ok(frame_at(&segment.path, index[found].1, self.salt.as_deref())?.filter(|value| seq_of(value) == Some(seq)))
    }

    // The index of a full segment, or the one made from it when it has none.
    fn index_of(&self, segment: &Segment) -> Result<Vec<(u64, u64)>, Trouble> {
        match read_index(&segment.path.with_extension("idx")) {
            Ok(index) => Ok(index),
            Err(Trouble::Io(err)) if err.kind() == io::ErrorKind::NotFound => self.make_index(segment),
            Err(Trouble::Damage(_)) => self.make_index(segment),
            Err(other) => Err(other),
        }
    }

    // The index of a full segment made from its frames, and written beside it.
    fn make_index(&self, segment: &Segment) -> Result<Vec<(u64, u64)>, Trouble> {
        let index = make_index_of(&segment.path, self.salt.as_deref())?;
        replace_file(&segment.path.with_extension("idx"), &index_bytes(&index))?;
        Ok(index)
    }

    /// The events up to this number, in their order, read from the segments that hold them.
    ///
    /// # Errors
    /// When a segment does not read.
    pub fn events_until(&self, seq: u64) -> Result<Vec<Value>, Trouble> {
        let mut out = Vec::new();
        for segment in self.archived_segments().iter().chain(&self.segments) {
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

    /// A checkpoint written, beside the last, of which only the last two are kept.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn checkpoint(&mut self, checkpoint: &Checkpoint) -> Result<(), Trouble> {
        let mut bytes = CHECKPOINT.to_vec();
        bytes.extend_from_slice(&checkpoint.n.to_le_bytes());
        bytes.extend_from_slice(&checkpoint.seq.to_le_bytes());
        bytes.extend_from_slice(&framed(&checkpoint.value, None));
        let dir = self.dir.join("checkpoints");
        replace_file(&dir.join(format!("{:016}.ckp", checkpoint.n)), &bytes)?;
        let mut held = checkpoint_paths(&dir)?;
        while held.len() > KEPT {
            fs::remove_file(held.remove(0))?;
        }
        sync_dir(&dir)?;
        Ok(())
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

    /// The events of these numbers written again as `change` gives them, each segment that holds one written again
    /// whole beside itself and renamed over itself; the checkpoints, which may hold what changed, are taken away.
    ///
    /// # Errors
    /// When a segment does not read, or the disk refuses.
    pub fn rewrite(&mut self, seqs: &[u64], change: &mut impl FnMut(Value) -> Value) -> Result<(), Trouble> {
        let mut wanted = seqs.to_vec();
        wanted.sort_unstable();
        wanted.dedup();
        let holds = |index: &[(u64, u64)]| index.iter().any(|(seq, _)| wanted.binary_search(seq).is_ok());
        // The checkpoints hold what changes, and none is needed to be right: they go first.
        let dir = self.dir.join("checkpoints");
        for path in checkpoint_paths(&dir)? {
            fs::remove_file(path)?;
        }
        sync_dir(&dir)?;
        let count = self.segments.len();
        for at in 0..count {
            let segment = self.segments[at].clone();
            let last = at + 1 == count;
            // A segment that holds none of the events is not read: its index says what it holds.
            let held = if last { holds(&self.index) } else { holds(&self.index_of(&segment)?) };
            if !held {
                continue;
            }
            let bytes = fs::read(&segment.path)?;
            let end = usize::try_from(segment.len).unwrap_or(usize::MAX).min(bytes.len());
            let mut out = bytes[..12].to_vec();
            let mut index = Vec::new();
            let mut place = 12;
            while place < end {
                let unread = || format!("unreadable log record at byte {place} of {}", segment.path.display());
                let Skimmed::Frame(seq, next) = skim_frame(&bytes, place, self.salt.as_deref()) else {
                    return damage(unread());
                };
                if let Some(seq) = seq {
                    index.push((seq, out.len() as u64));
                }
                // A frame that does not change is kept as its bytes are; one that does is read, changed, and framed.
                if seq.is_some_and(|seq| wanted.binary_search(&seq).is_ok()) {
                    let Found::Frame(value, _) = read_frame(&bytes, place, self.salt.as_deref()) else {
                        return damage(unread());
                    };
                    out.extend_from_slice(&framed(&change(value), self.salt.as_deref()));
                } else {
                    out.extend_from_slice(&bytes[place..next]);
                }
                place = next;
            }
            // The index of a full segment goes before the segment and comes back after it, so one that a stop left
            // out of date is not there, and is made again from the segment.
            let idx = segment.path.with_extension("idx");
            if !last && idx.exists() {
                fs::remove_file(&idx)?;
                sync_dir(&self.dir.join("segments"))?;
            }
            replace_file(&segment.path, &out)?;
            self.segments[at].len = out.len() as u64;
            if last {
                self.last = OpenOptions::new().append(true).open(&segment.path)?;
                self.index = index;
            } else {
                replace_file(&idx, &index_bytes(&index))?;
            }
        }
        Ok(())
    }

    /// The full segments whose frames all come at or before the oldest checkpoint kept moved into the archive, each
    /// sealed in its chain, so opening the log from either checkpoint reads none of them; with `keep_checkpoint`, that
    /// checkpoint copied into the archive first, where it stands after them. Whether any was moved.
    ///
    /// # Errors
    /// When a segment does not read, or the disk refuses.
    pub fn archive_old(&mut self, keep_checkpoint: bool) -> Result<bool, Trouble> {
        let paths = checkpoint_paths(&self.dir.join("checkpoints"))?;
        let Some(oldest) = paths.first() else { return Ok(false) };
        let Some(n) = oldest.file_stem().and_then(|stem| stem.to_str()?.parse::<u64>().ok()) else { return Ok(false) };
        // A segment goes once the next begins after the checkpoint's last frame; the last is never moved.
        let count = self.segments.len();
        let moving = (0..count.saturating_sub(1)).take_while(|at| self.segments[at + 1].first <= n + 1).count();
        if moving == 0 {
            return Ok(false);
        }
        if self.archive.is_none() {
            self.archive = Some(Archive::create(&self.dir)?);
        }
        let archive = self.archive.as_mut().expect("an archive");
        if keep_checkpoint {
            archive.keep_checkpoint(oldest)?;
        }
        // One at a time, each out of the list once it is in the archive, so a refusal of the disk leaves the store as
        // its files are.
        for _ in 0..moving {
            let segment = self.segments[0].clone();
            // Its index goes with it, made when it is not there.
            let idx = segment.path.with_extension("idx");
            if !idx.exists() {
                let made = make_index_of(&segment.path, self.salt.as_deref())?;
                replace_file(&idx, &index_bytes(&made))?;
            }
            let archive = self.archive.as_mut().expect("an archive");
            archive.take(segment.first, &segment.path, &idx, self.salt.as_deref())?;
            self.segments.remove(0);
        }
        Ok(true)
    }

    /// The events of the archive's segments whose last event is older than `before` that `remove` says go, removed:
    /// of those `only` holds an event of, or of those none was removed from yet. Whether any was.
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
        let Some(archive) = &mut self.archive else { return Ok(false) };
        let mut any = false;
        for segment in archive.segments() {
            if segment.path.is_none() || segment.last_time >= before {
                continue;
            }
            let wanted = match only {
                Some(seqs) => seqs.iter().any(|seq| (segment.first_seq..=segment.last_seq).contains(seq)),
                None => !segment.removed,
            };
            if wanted {
                any |= archive.remove(segment.first, salt.as_deref(), remove)?;
            }
        }
        Ok(any)
    }

    /// The checkpoints of the archive that are older than the newest one older than `before` deleted: the state at an
    /// instant the log still holds the events of is worked out from that one or a later one.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn forget_old_checkpoints(&mut self, before: i64) -> Result<(), Trouble> {
        let Some(archive) = &self.archive else { return Ok(()) };
        let mut older: Vec<PathBuf> = Vec::new();
        for path in archive.checkpoint_paths()? {
            let time = if let Some(time) = self.archived_times.get(&path) {
                *time
            } else {
                let time = one_frame(&fs::read(&path)?, CHECKPOINT, 16)
                    .and_then(|value| match value.field("time") {
                        Some(Value::Int(time)) => Some(*time),
                        _ => None,
                    })
                    .unwrap_or(i64::MIN);
                self.archived_times.insert(path.clone(), time);
                time
            };
            if time < before {
                older.push(path);
            }
        }
        older.pop();
        for path in &older {
            fs::remove_file(path)?;
            self.archived_times.remove(path);
        }
        if !older.is_empty() {
            sync_dir(archive.dir())?;
        }
        Ok(())
    }

    /// The checkpoints a log may be read from, the newest first: those of `checkpoints/`, and then those of the archive,
    /// each that reads.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn checkpoints(&self) -> Result<Vec<Checkpoint>, Trouble> {
        let mut paths = checkpoint_paths(&self.dir.join("checkpoints"))?;
        paths.reverse();
        if let Some(archive) = &self.archive {
            let mut kept = archive.checkpoint_paths()?;
            kept.reverse();
            paths.extend(kept);
        }
        let mut out = Vec::new();
        for path in paths {
            let bytes = fs::read(&path)?;
            if let Some(value) = one_frame(&bytes, CHECKPOINT, 16) {
                out.push(Checkpoint { n: u64_at(&bytes, 4), seq: u64_at(&bytes, 12), value });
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
        copy_dir(&self.dir, to)
    }
}

/// A copy of the store in a folder in a folder that is not there, read from the disk as another process writes it.
///
/// # Errors
/// When the disk refuses.
pub fn copy_dir(from: &Path, to: &Path) -> Result<(), Trouble> {
    fs::create_dir(to)?;
    fs::create_dir(to.join("segments"))?;
    fs::create_dir(to.join("checkpoints"))?;
    fs::copy(from.join("root"), to.join("root"))?;
    let root = one_frame(&fs::read(from.join("root"))?, ROOT, 0);
    let salt = root.as_ref().and_then(salt_of);
    for path in checkpoint_paths(&from.join("checkpoints"))? {
        fs::copy(&path, to.join("checkpoints").join(path.file_name().expect("a name")))?;
    }
    // The archive after the root, so its chain holds at least the records the root counts; a segment archived while
    // the copy is made is found in the archive when it is no longer among the segments.
    let archived = from.join("archive");
    if archived.is_dir() {
        fs::create_dir(to.join("archive"))?;
        for entry in fs::read_dir(&archived)? {
            let path = entry?.path();
            let name = path.file_name().expect("a name").to_string_lossy().into_owned();
            let beside = path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("tmp"));
            if path.is_file() && !beside {
                fs::copy(&path, to.join("archive").join(&name))?;
            }
        }
    }
    let segments = segments_of(from)?;
    for (at, segment) in segments.iter().enumerate() {
        let name = segment.path.file_name().expect("a name");
        let mut bytes = match fs::read(&segment.path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound && archived.join(name).is_file() => {
                fs::create_dir_all(to.join("archive"))?;
                for ext in ["seg", "idx"] {
                    let moved = archived.join(name).with_extension(ext);
                    if moved.is_file() {
                        fs::copy(&moved, to.join("archive").join(moved.file_name().expect("a name")))?;
                    }
                }
                continue;
            }
            Err(err) => return Err(err.into()),
        };
        if at + 1 == segments.len() {
            // The last is copied up to the last frame that reads: what follows is a commit being written.
            let mut place = 12;
            while let Skimmed::Frame(_, next) = skim_frame(&bytes, place, salt.as_deref()) {
                place = next;
            }
            bytes.truncate(place.min(bytes.len()));
        } else {
            fs::copy(segment.path.with_extension("idx"), to.join("segments").join(name).with_extension("idx"))?;
        }
        fs::write(to.join("segments").join(name), &bytes)?;
    }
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
        Reading::FromCheckpoint => {
            let checkpoint = last_checkpoint(dir)?;
            let from = checkpoint.as_ref().map_or(0, |checkpoint| checkpoint.n);
            (checkpoint, from)
        }
        Reading::After(n) => (None, n),
        Reading::Whole | Reading::Look => (None, 0),
    })
}

// The archive of a store, held to what its root seals of it; what a stop left half done in it is finished, unless
// the log is only looked at.
fn open_archive(dir: &Path, root: &Value, reading: Reading, salt: Option<&[u8]>) -> Result<Option<Archive>, Trouble> {
    let mut archive = Archive::read(dir)?;
    if let Some(archive) = &mut archive {
        archive.check_anchor(root)?;
        if reading != Reading::Look {
            archive.trim()?;
            archive.finish(salt)?;
            archive.seal_moved(salt)?;
        }
    } else if root.field("archive").is_some() {
        return damage(format!("the root of {} seals an archive that is not there", dir.display()));
    }
    Ok(archive)
}

// The frames of the archive after one, in order: a segment whose frames all come at or before it is not read, and one
// it falls inside is read from it, which a segment events were removed from cannot be, since its frames are no longer
// where they were counted.
fn archived_frames(archive: &Archive, from: u64, salt: Option<&[u8]>, frames: &mut Vec<Value>) -> Result<(), Trouble> {
    for segment in archive.segments() {
        if segment.first + segment.frames <= from + 1 {
            continue;
        }
        let Some(path) = &segment.path else { continue };
        if segment.removed && from >= segment.first {
            return damage(format!(
                "the log is read from frame {from}, inside the archive's segment at frame {}, whose events were removed",
                segment.first
            ));
        }
        let bytes = fs::read(path)?;
        if !bytes.starts_with(&SEGMENT) || bytes.len() < 12 || u64_at(&bytes, 4) != segment.first {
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
            }
            n += 1;
            place = next;
        }
    }
    Ok(())
}

fn write_root(dir: &Path, root: &Value) -> io::Result<()> {
    let mut bytes = ROOT.to_vec();
    bytes.extend_from_slice(&framed(root, None));
    replace_file(&dir.join("root"), &bytes)
}

// The frame at a place of a segment, read alone: its length, then its bytes and its sum; none when it is not one.
fn frame_at(path: &Path, place: u64, salt: Option<&[u8]>) -> Result<Option<Value>, Trouble> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(place))?;
    let mut length = [0u8; 4];
    if file.read_exact(&mut length).is_err() {
        return Ok(None);
    }
    let size = u32::from_le_bytes(length) as usize;
    let mut bytes = vec![0u8; 8 + size];
    bytes[..4].copy_from_slice(&length);
    if file.read_exact(&mut bytes[4..]).is_err() {
        return Ok(None);
    }
    Ok(match read_frame(&bytes, 0, salt) {
        Found::Frame(value, _) => Some(value),
        _ => None,
    })
}

// The index of a segment, made from its frames.
fn make_index_of(path: &Path, salt: Option<&[u8]>) -> Result<Vec<(u64, u64)>, Trouble> {
    let bytes = fs::read(path)?;
    let mut index = Vec::new();
    let mut place = 12;
    while place < bytes.len() {
        let Skimmed::Frame(seq, next) = skim_frame(&bytes, place, salt) else {
            return damage(format!("unreadable log record at byte {place} of {}", path.display()));
        };
        if let Some(seq) = seq {
            index.push((seq, place as u64));
        }
        place = next;
    }
    Ok(index)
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

// The checkpoints of a store, the oldest first.
fn checkpoint_paths(dir: &Path) -> Result<Vec<PathBuf>, Trouble> {
    let mut paths: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "ckp") {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

// The last checkpoint that reads; one that does not is passed over, since none is ever needed to be right.
fn last_checkpoint(dir: &Path) -> Result<Option<Checkpoint>, Trouble> {
    for path in checkpoint_paths(&dir.join("checkpoints"))?.into_iter().rev() {
        let bytes = fs::read(&path)?;
        if let Some(value) = one_frame(&bytes, CHECKPOINT, 16) {
            return Ok(Some(Checkpoint { n: u64_at(&bytes, 4), seq: u64_at(&bytes, 12), value }));
        }
    }
    Ok(None)
}

// How many frames the bytes after a place look to hold, each by its length, however far it can be followed.
fn tail_frames(bytes: &[u8], from: usize) -> u64 {
    let mut frames = 0;
    let mut at = from;
    while at < bytes.len() {
        frames += 1;
        if bytes.len() - at < 8 {
            break;
        }
        let length = u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]) as usize;
        let next = at.saturating_add(8).saturating_add(length);
        if next > bytes.len() || next <= at {
            break;
        }
        at = next;
    }
    frames
}
