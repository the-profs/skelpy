//! The archive of a store ([the log](../../../../docs/spec/log.md#the-archive)): the segments that came before the
//! checkpoints a server opens from, moved out of `segments/` whole, each sealed in a chain of records, the hash of its
//! file and the link of the record before it, whose last link the root holds. A retention the program declares removes
//! from them the events that hold nothing of a person's that still opens, and the chain says it.
//!
//! A server opens it from its end: the records the root counts were checked when they were written, so it reads only
//! the last of them, whose link the root holds, and those after it, which a stop left unsealed; the rest of the chain is
//! read, without its links, the first time something asks of a segment, and kept in memory as a summary. What looks at
//! the log as evidence reads the chain whole and checks every link.

use super::keys::{person_of, subjects_of};
use super::store::{SEGMENT, Trouble};
use crate::disk::{self, sync_dir};
use skelpy_core::hash::Sha256;
use skelpy_core::log::event::{ARCHIVE_FORMAT, LOG_FORMAT, int_of};
use skelpy_core::log::frame::{Found, Skimmed, frame_into, frame_kind, read_frame, skim_frame};
use skelpy_core::value::{Value, hex};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The first bytes of the chain.
pub const CHAIN: [u8; 4] = *b"SKA1";
/// How many bytes a record of the chain takes.
pub const RECORD: usize = 144;
/// The first bytes of `archive/kept`, what the events a retention kept in each segment depend on.
pub const KEPT: [u8; 4] = *b"SKK1";

// The records read at a time when the chain is read from its end back.
const BACK: usize = 512;

/// A record of the chain: a segment archived, or events removed from one, and what its file holds then.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// 1, archived; 2, events removed.
    pub kind: u8,
    /// The number of its first frame.
    pub first: u64,
    /// How many frames it held when it was archived.
    pub frames: u64,
    /// Its first and last event when it was archived; 0 for none.
    pub first_seq: u64,
    /// Its last event when it was archived.
    pub last_seq: u64,
    /// The time of its first and last event when it was archived.
    pub first_time: i64,
    /// The time of its last event when it was archived.
    pub last_time: i64,
    /// How many events it held when it was archived, and how many it holds now.
    pub events: u64,
    /// How many events it holds now.
    pub kept: u64,
    /// The length and the hash of its file now: none, of no bytes, when every frame was removed.
    pub bytes: u64,
    /// The hash of its file now.
    pub hash: [u8; 32],
    /// The SHA-256 of the link before and of the bytes of this record before it.
    pub link: [u8; 32],
}

impl Record {
    // The bytes of the record before its link.
    fn head(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(RECORD);
        out.push(self.kind);
        out.extend_from_slice(&[0; 7]);
        for value in [self.first, self.frames, self.first_seq, self.last_seq] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.first_time.to_le_bytes());
        out.extend_from_slice(&self.last_time.to_le_bytes());
        for value in [self.events, self.kept, self.bytes] {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&self.hash);
        out
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = self.head();
        out.extend_from_slice(&self.link);
        out
    }

    // A record from its 144 bytes; none when they are not one: a kind other than 1 or 2, or other than zeros after it.
    fn read(bytes: &[u8]) -> Option<Record> {
        if bytes.len() != RECORD || !matches!(bytes[0], 1 | 2) || bytes[1..8].iter().any(|byte| *byte != 0) {
            return None;
        }
        let u = |at: usize| u64_at(bytes, at);
        let mut hash = [0; 32];
        hash.copy_from_slice(&bytes[80..112]);
        let mut link = [0; 32];
        link.copy_from_slice(&bytes[112..144]);
        Some(Record {
            kind: bytes[0],
            first: u(8),
            frames: u(16),
            first_seq: u(24),
            last_seq: u(32),
            first_time: u(40).cast_signed(),
            last_time: u(48).cast_signed(),
            events: u(56),
            kept: u(64),
            bytes: u(72),
            hash,
            link,
        })
    }
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut eight = [0; 8];
    eight.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(eight)
}

// The link of a record after the link before it.
fn link_of(before: &[u8; 32], head: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(before);
    hash.update(head);
    hash.finish()
}

/// The record of a segment as the archive takes it, from the bytes of its file: its frames, which are held to how
/// many the store knows it holds, its events, and its hash. It reads nothing an archive holds, so it is made of a full
/// segment before the archive takes it, on whatever thread.
///
/// # Errors
/// When the bytes are not a segment's, or do not hold the frames said.
pub fn record_of(first: u64, bytes: &[u8], frames: Option<u64>, salt: Option<&[u8]>) -> Result<Record, Trouble> {
    let held = frames_of(bytes, first, salt)?;
    if frames.is_some_and(|frames| frames != held.frames) {
        return damage(format!("the segment at frame {first} does not hold the frames before the next"));
    }
    Ok(Record {
        kind: 1,
        first,
        frames: held.frames,
        first_seq: held.first.map_or(0, |(seq, _)| seq),
        last_seq: held.last.map_or(0, |(seq, _)| seq),
        first_time: held.first.map_or(0, |(_, time)| time),
        last_time: held.last.map_or(0, |(_, time)| time),
        events: held.events,
        kept: held.events,
        bytes: bytes.len() as u64,
        hash: sha(bytes),
        link: [0; 32],
    })
}

/// The SHA-256 of some bytes.
fn sha(bytes: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(bytes);
    hash.finish()
}

/// A segment of the archive as its last record says it.
#[derive(Clone, Debug)]
pub struct Archived {
    /// The number of its first frame.
    pub first: u64,
    /// How many frames it held when it was archived.
    pub frames: u64,
    /// Its file, when it has one: what a stop left beside it, when only its renaming is left to do and the log is only
    /// looked at.
    pub path: Option<PathBuf>,
    /// Its first event when it was archived.
    pub first_seq: u64,
    /// Its last event when it was archived.
    pub last_seq: u64,
    /// The time of its first event when it was archived.
    pub first_time: i64,
    /// The time of its last event when it was archived.
    pub last_time: i64,
    /// How many events it held when it was archived.
    pub events: u64,
    /// How many it holds now.
    pub kept: u64,
    /// The length of its file now; 0 when every frame was removed.
    pub bytes: u64,
    /// The hash of its file now.
    pub hash: [u8; 32],
    /// Whether events were removed from it.
    pub removed: bool,
    // Of a log only looked at: deleted by its record, and its files left by a stop, which the next writer deletes.
    left: bool,
}

impl Archived {
    fn of(dir: &Path, record: &Record) -> Archived {
        Archived {
            first: record.first,
            frames: record.frames,
            path: (record.bytes > 0).then(|| dir.join(name(record.first, "seg"))),
            first_seq: record.first_seq,
            last_seq: record.last_seq,
            first_time: record.first_time,
            last_time: record.last_time,
            events: record.events,
            kept: record.kept,
            bytes: record.bytes,
            hash: record.hash,
            removed: record.kept < record.events,
            left: false,
        }
    }

    // A record of kind 2 of it, as it is now.
    fn removal(&self, kept: u64, bytes: &[u8]) -> Record {
        Record {
            kind: 2,
            first: self.first,
            frames: self.frames,
            first_seq: self.first_seq,
            last_seq: self.last_seq,
            first_time: self.first_time,
            last_time: self.last_time,
            events: self.events,
            kept,
            bytes: bytes.len() as u64,
            hash: sha(bytes),
            link: [0; 32],
        }
    }
}

// The chain in memory: its records, and each segment as its last record says it, in order, with what is asked of them
// worked out once.
#[derive(Debug, Default)]
struct Summary {
    records: Vec<Record>,
    segments: Vec<Archived>,
    // The segments that hold events, by their place in `segments`: their events follow each other.
    with_events: Vec<usize>,
    removed_any: bool,
    // The last event of the last segment events were removed from.
    removed_last: u64,
}

impl Summary {
    // A record added, held to the order of the chain: each segment after the one before it, the first at frame 1, of
    // one frame at least; events removed only from one archived, and no more kept than it held.
    fn add(&mut self, dir: &Path, record: Record) -> Result<(), String> {
        let number = self.records.len() + 1;
        if record.kind == 1 {
            let next = self.segments.last().map_or(1, |one| one.first + one.frames);
            if record.first != next {
                return Err(format!("the archive's segment at frame {} follows frame {}", record.first, next - 1));
            }
            if record.frames == 0 {
                return Err(format!("record {number} of the archive archives a segment of no frames"));
            }
            if record.kept != record.events {
                return Err(format!(
                    "record {number} of the archive archives {} events and keeps {}",
                    record.events, record.kept
                ));
            }
            if record.events > 0 {
                self.with_events.push(self.segments.len());
            }
            self.segments.push(Archived::of(dir, &record));
        } else {
            let Some(at) = self.find(record.first) else {
                return Err(format!(
                    "the archive removes events from frame {}, which it did not archive",
                    record.first
                ));
            };
            let was = &mut self.segments[at];
            if was.frames != record.frames || was.events != record.events || record.kept > record.events {
                return Err(format!("the archive's record of frame {} does not fit its segment", record.first));
            }
            let now = Archived::of(dir, &record);
            was.path = now.path;
            was.kept = record.kept;
            was.bytes = record.bytes;
            was.hash = record.hash;
            was.left = false;
            if record.kept < record.events {
                was.removed = true;
                self.removed_any = true;
                self.removed_last = self.removed_last.max(was.last_seq);
            }
        }
        self.records.push(record);
        Ok(())
    }

    // The place of a segment by its first frame.
    fn find(&self, first: u64) -> Option<usize> {
        self.segments.binary_search_by_key(&first, |one| one.first).ok()
    }

    // The place of the segment whose events, when it was archived, went round this one.
    fn holding(&self, seq: u64) -> Option<usize> {
        let at = self.with_events.partition_point(|at| self.segments[*at].last_seq < seq);
        let at = *self.with_events.get(at)?;
        (self.segments[at].first_seq <= seq).then_some(at)
    }
}

/// What a retention depends on to keep the events it kept in a segment: the subjects of the keys of the values that
/// still opened in them, and the first end of a day of a value kept for a time; once a key goes or the day ends, the
/// segment is looked at again.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Holds {
    subjects: BTreeSet<String>,
    until: Option<i64>,
}

impl Holds {
    // What an event kept holds that still opens.
    fn add(&mut self, value: &Value, now: i64, holds: &dyn Fn(&str) -> bool) {
        let found = std::cell::RefCell::new(Vec::new());
        let _ = value.any(&|item| {
            if let Value::Locked(locked) = item {
                found.borrow_mut().push((subjects_of(&locked.subject, locked.until), locked.until));
            }
            false
        });
        for (subjects, until) in found.into_inner() {
            // A value of several people opens while each has a key.
            if until.is_some_and(|until| until <= now) || !subjects.iter().all(|subject| holds(subject)) {
                continue;
            }
            if let Some(until) = until {
                self.until = Some(self.until.map_or(until, |was| was.min(until)));
            }
            self.subjects.extend(subjects);
        }
    }
}

// Of a segment looked at by a retention that removed nothing: what it was then, and what its kept events hold.
#[derive(Clone, Debug)]
struct Settled {
    hash: [u8; 32],
    holds: Holds,
}

// What a retention knows of the archive, read from `archive/kept` the first time a retention runs in a process and kept
// in memory: the segments looked at with nothing to remove, and those to look at again.
#[derive(Debug, Default)]
struct Retained {
    settled: HashMap<u64, Settled>,
    // The segments whose kept events hold a person's values, by the person's hex.
    by_person: HashMap<String, Vec<u64>>,
    // The segments to look at again when a day ends.
    by_until: BTreeMap<i64, Vec<u64>>,
    pending: BTreeSet<u64>,
    // The place in the segments of the first not yet passed over by a retention in this process.
    cursor: usize,
    // How many entries `archive/kept` holds, and its length.
    written: usize,
    length: u64,
}

impl Retained {
    fn settle(&mut self, first: u64, settled: Settled) {
        for subject in &settled.holds.subjects {
            let person = person_of(subject).to_string();
            self.by_person.entry(person).or_default().push(first);
        }
        if let Some(until) = settled.holds.until {
            self.by_until.entry(until).or_default().push(first);
        }
        self.pending.remove(&first);
        self.settled.insert(first, settled);
    }

    fn unsettle(&mut self, first: u64) {
        if self.settled.remove(&first).is_some() {
            self.pending.insert(first);
        }
    }
}

/// What a retention does to a segment.
#[derive(Debug)]
enum Pass {
    // Its file is gone: every frame was removed.
    Gone,
    // Events were removed, and its record written.
    Removed,
    // Nothing was removed, and what the events kept depend on.
    Kept(Holds),
}

/// A checkpoint kept in the archive: the last frame it is of, its time when its name says it, and its file.
#[derive(Clone, Debug)]
pub struct KeptCheckpoint {
    /// The last frame it is of.
    pub n: u64,
    /// Its time, from its name, or read from it once.
    pub time: Option<i64>,
    /// Its file.
    pub path: PathBuf,
}

/// The archive of a store.
#[derive(Debug)]
pub struct Archive {
    dir: PathBuf,
    // How many records the chain holds, and the link of the last.
    count: usize,
    head: [u8; 32],
    // How many records the root sealed when the archive was opened.
    sealed: usize,
    // The frame after the last of the archive, and the last event it held when its segments were archived.
    end: u64,
    last_seq: u64,
    // Opened only to be looked at: nothing is written.
    look: bool,
    // The records after those the root sealed, read when the archive was opened, for what a stop left half done.
    tail: Vec<Record>,
    summary: OnceLock<Result<Summary, String>>,
    // Whether any event was removed, and the last event of the last segment events were removed from, read from the
    // chain's bytes alone when the summary is not.
    removed: OnceLock<Result<(bool, u64), String>>,
    retained: Option<Retained>,
    checkpoints: Option<Vec<KeptCheckpoint>>,
}

fn damage<T>(why: impl Into<String>) -> Result<T, Trouble> {
    Err(Trouble::Damage(why.into()))
}

fn name(first: u64, ext: &str) -> String {
    format!("{first:016}.{ext}")
}

/// The folder of the archive where a file is written before it takes its place, so what a stop leaves half written is
/// found by listing it alone, which holds nothing but what a stop left, and not the whole archive.
const PENDING: &str = "pending";

// Where a segment's new bytes are written before they take its place.
fn pending_segment(dir: &Path, first: u64) -> PathBuf {
    dir.join(PENDING).join(name(first, "seg"))
}

// A file of the archive replaced whole, durably: written in `pending` and made durable, then moved to its place.
fn replace_in_archive(dir: &Path, path: &Path, bytes: &[u8]) -> Result<(), Trouble> {
    let pending = dir.join(PENDING);
    disk::make_dir(&pending)?;
    let beside = pending.join(path.file_name().unwrap_or_default());
    disk::write_file(&beside, bytes)?;
    disk::rename(&beside, path)?;
    sync_dir(&pending)?;
    sync_dir(dir)?;
    Ok(())
}

// A file taken away, when it is there.
fn remove_if_there(path: &Path) -> Result<bool, Trouble> {
    if !path.exists() {
        return Ok(false);
    }
    match disk::remove(path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(err) => Err(err.into()),
    }
}

/// The root's word for the archive: how many records it sealed and the link of the last; none when it says none, which
/// only a root of format 4 may, written before its store had an archive, and one of format 6 by saying it.
///
/// # Errors
/// When the root says an archive in another form, or is of format 5 or later and does not say of one.
pub fn anchor_of(root: &Value) -> Result<Option<(usize, [u8; 32])>, Trouble> {
    let format = int_of(root, "format");
    let Some(anchor) = root.field("archive") else {
        if format >= ARCHIVE_FORMAT {
            return damage("the root is of the format of a log with an archive, and says no archive");
        }
        return Ok(None);
    };
    if format >= LOG_FORMAT && *anchor == Value::None {
        return Ok(None);
    }
    let count = match anchor.field("records") {
        Some(Value::Int(count)) => {
            usize::try_from(*count).map_err(|_| Trouble::Damage("the root's archive says no records".into()))?
        }
        _ => return damage("the root's archive says no records"),
    };
    let Some(Value::Text(link)) = anchor.field("link") else { return damage("the root's archive says no link") };
    let Some(link) = unhex(link) else { return damage("the root's archive says no link") };
    Ok(Some((count, link)))
}

// 64 small hex digits as 32 bytes.
fn unhex(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64 {
        return None;
    }
    let mut out = [0; 32];
    for (at, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok()?;
    }
    Some(out)
}

// The records of the chain from one to another, read from its file, each of the form of a record.
fn read_records(file: &mut File, path: &Path, from: usize, to: usize) -> Result<Vec<Record>, Trouble> {
    if from >= to {
        return Ok(Vec::new());
    }
    let mut bytes = vec![0; (to - from) * RECORD];
    file.seek(SeekFrom::Start(4 + (from * RECORD) as u64))?;
    file.read_exact(&mut bytes)?;
    bytes
        .chunks_exact(RECORD)
        .enumerate()
        .map(|(at, chunk)| {
            Record::read(chunk).ok_or_else(|| {
                Trouble::Damage(format!("record {} of {} is not a record", from + at + 1, path.display()))
            })
        })
        .collect()
}

// The last record before a place of the chain that passes a test, read back from there a few records at a time.
fn last_before(
    file: &mut File,
    path: &Path,
    before: usize,
    test: &dyn Fn(&Record) -> bool,
) -> Result<Option<Record>, Trouble> {
    let mut to = before;
    while to > 0 {
        let from = to.saturating_sub(BACK);
        let records = read_records(file, path, from, to)?;
        if let Some(found) = records.into_iter().rev().find(|record| test(record)) {
            return Ok(Some(found));
        }
        to = from;
    }
    Ok(None)
}

// Whether any record of the chain, up to a count of them, removed events, and the last event of the last segment one
// removed events from: the chain read a block at a time, and only each record's kind and counts looked at.
fn scan_removed(path: &Path, count: usize) -> Result<(bool, u64), Trouble> {
    const BLOCK: usize = 455 * RECORD;
    let mut out = (false, 0);
    if count == 0 {
        return Ok(out);
    }
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(4))?;
    let mut buffer = vec![0u8; BLOCK];
    let mut left = count * RECORD;
    while left > 0 {
        let take = left.min(BLOCK);
        file.read_exact(&mut buffer[..take])?;
        for record in buffer[..take].chunks_exact(RECORD) {
            if record[0] == 2 && u64_at(record, 64) < u64_at(record, 56) {
                out = (true, out.1.max(u64_at(record, 32)));
            }
        }
        left -= take;
    }
    Ok(out)
}

// The chain's bytes, and how many records it holds whole, up to a count of them, from its byte 4 on; a file of no bytes,
// or of some of the magic only, which a stop left as it began the chain, holds none.
fn chain_bytes(path: &Path, count: usize) -> Result<(Vec<u8>, usize), Trouble> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(err.into()),
    };
    if bytes.len() < CHAIN.len() && CHAIN.starts_with(&bytes) {
        return Ok((Vec::new(), 0));
    }
    if !bytes.starts_with(&CHAIN) {
        return damage(format!("{} is not a chain", path.display()));
    }
    let whole = ((bytes.len() - 4) / RECORD).min(count);
    Ok((bytes, whole))
}

impl Archive {
    fn empty(dir: PathBuf, look: bool) -> Archive {
        Archive {
            dir,
            count: 0,
            head: [0; 32],
            sealed: 0,
            end: 1,
            last_seq: 0,
            look,
            tail: Vec::new(),
            summary: OnceLock::new(),
            removed: OnceLock::new(),
            retained: None,
            checkpoints: None,
        }
    }

    /// The archive of a store's folder, its chain read whole and its links checked, as what looks at a log as evidence
    /// reads it; none when it has none. Nothing is written.
    ///
    /// # Errors
    /// When its chain is damaged, or the disk refuses.
    pub fn read(store: &Path) -> Result<Option<Archive>, Trouble> {
        let dir = store.join("archive");
        if !dir.is_dir() {
            return Ok(None);
        }
        let path = dir.join("chain");
        let (bytes, whole) = chain_bytes(&path, usize::MAX)?;
        let body = bytes.get(4..4 + whole * RECORD).unwrap_or_default();
        let mut summary = Summary::default();
        let mut before = [0u8; 32];
        for (at, chunk) in body.chunks_exact(RECORD).enumerate() {
            let Some(record) = Record::read(chunk) else {
                return damage(format!("record {} of {} is not a record", at + 1, path.display()));
            };
            if link_of(&before, &chunk[..112]) != record.link {
                return damage(format!("record {} of {} does not follow the one before it", at + 1, path.display()));
            }
            before = record.link;
            summary.add(&dir, record).map_err(Trouble::Damage)?;
        }
        let mut archive = Archive::empty(dir, true);
        archive.count = summary.records.len();
        archive.sealed = archive.count;
        archive.head = before;
        archive.end = summary.segments.last().map_or(1, |one| one.first + one.frames);
        archive.last_seq = summary.segments.iter().map(|one| one.last_seq).max().unwrap_or(0);
        archive.summary = OnceLock::from(Ok(summary));
        Ok(Some(archive))
    }

    /// The archive of a store's folder as a server opens it, held to what its root seals: the last record the root
    /// counts read, with its link, and those after it, which a stop left unsealed, each linked to the one before it;
    /// the records before are read when something asks of them. None when it has none.
    ///
    /// # Errors
    /// When the root seals an archive that is not there, a chain cut back or changed, or the disk refuses.
    pub fn open(store: &Path, root: &Value) -> Result<Option<Archive>, Trouble> {
        let anchor = anchor_of(root)?;
        let dir = store.join("archive");
        if !dir.is_dir() {
            if anchor.is_some() {
                return damage(format!("the root of {} seals an archive that is not there", store.display()));
            }
            return Ok(None);
        }
        let path = dir.join("chain");
        let (count, link) = anchor.unwrap_or((0, [0; 32]));
        let mut archive = Archive::empty(dir, false);
        archive.sealed = count;
        let mut file = match File::open(&path) {
            Ok(file) => Some(file),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err.into()),
        };
        let length = match &file {
            Some(file) => file.metadata()?.len(),
            None => 0,
        };
        let mut magic = vec![0; usize::try_from(length.min(4)).unwrap_or(4)];
        if let Some(file) = &mut file {
            file.read_exact(&mut magic)?;
        }
        let begun = magic.len() < CHAIN.len() && CHAIN.starts_with(&magic);
        if !begun && magic != CHAIN {
            return damage(format!("{} is not a chain", path.display()));
        }
        let whole = usize::try_from(length.saturating_sub(4)).unwrap_or(usize::MAX) / RECORD;
        if count > whole {
            return damage(format!("the root counts {count} records of the archive, and its chain holds {whole}"));
        }
        if count == 0 && link != [0; 32] {
            return damage("the archive's chain is not the one the root sealed");
        }
        let Some(mut file) = file.filter(|_| whole > 0) else { return Ok(Some(archive)) };
        // The record before the last the root counts gives the link the last is made from.
        let start = count.saturating_sub(2);
        let records = read_records(&mut file, &path, start, whole)?;
        let checked = count.saturating_sub(1);
        let mut before = if count >= 2 { records[0].link } else { [0; 32] };
        for (at, record) in records.iter().enumerate().skip(checked - start) {
            let number = start + at + 1;
            if link_of(&before, &record.head()) != record.link {
                return damage(format!("record {number} of {} does not follow the one before it", path.display()));
            }
            if number == count && record.link != link {
                return damage("the archive's chain is not the one the root sealed");
            }
            before = record.link;
        }
        archive.count = whole;
        archive.head = before;
        // Where the archive ended at the records the root sealed, and the records after them, each segment archived
        // after the one before it.
        let sealed_records = &records[..count - start];
        let is_archived = |record: &Record| record.kind == 1;
        let last = match sealed_records.iter().rev().find(|record| is_archived(record)) {
            Some(found) => Some(found.clone()),
            None => last_before(&mut file, &path, start, &is_archived)?,
        };
        let mut end = last.as_ref().map_or(1, |record| record.first + record.frames);
        let mut last_seq = None;
        let tail: Vec<Record> = records[count - start..].to_vec();
        for (at, record) in tail.iter().enumerate() {
            let number = count + at + 1;
            if record.kind == 1 {
                if record.first != end {
                    return damage(format!(
                        "the archive's segment at frame {} follows frame {}",
                        record.first,
                        end - 1
                    ));
                }
                if record.frames == 0 || record.kept != record.events {
                    return damage(format!("record {number} of {} does not fit its segment", path.display()));
                }
                end = record.first + record.frames;
                if record.events > 0 {
                    last_seq = Some(record.last_seq);
                }
            } else if record.first >= end || record.kept > record.events {
                return damage(format!("the archive's record of frame {} does not fit its segment", record.first));
            }
        }
        let with_events = |record: &Record| record.kind == 1 && record.events > 0;
        archive.last_seq = match last_seq {
            Some(seq) => seq,
            None => match sealed_records.iter().rev().find(|record| with_events(record)) {
                Some(found) => found.last_seq,
                None => last_before(&mut file, &path, start, &with_events)?.map_or(0, |record| record.last_seq),
            },
        };
        archive.end = end;
        archive.tail = tail;
        Ok(Some(archive))
    }

    /// An archive made in a store's folder, its chain begun with its magic and made durable, with no record yet.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn create(store: &Path) -> Result<Archive, Trouble> {
        let dir = store.join("archive");
        disk::make_dir(&dir)?;
        disk::write_file(&dir.join("chain"), &CHAIN)?;
        sync_dir(&dir)?;
        sync_dir(store)?;
        let archive = Archive::empty(dir, false);
        let _ = archive.summary.set(Ok(Summary::default()));
        let _ = archive.removed.set(Ok((false, 0)));
        Ok(archive)
    }

    /// The folder.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// How many records the chain holds, and the link of the last.
    #[must_use]
    pub fn head(&self) -> (usize, [u8; 32]) {
        (self.count, self.head)
    }

    // The summary, read from the chain the first time it is asked for.
    fn summary(&self) -> Result<&Summary, Trouble> {
        let loaded = self.summary.get_or_init(|| self.load_summary().map_err(|err| err.to_string()));
        loaded.as_ref().map_err(|why| Trouble::Damage(why.clone()))
    }

    fn summary_mut(&mut self) -> Result<&mut Summary, Trouble> {
        self.summary()?;
        match self.summary.get_mut() {
            Some(Ok(summary)) => Ok(summary),
            Some(Err(why)) => Err(Trouble::Damage(why.clone())),
            None => damage("the archive's chain was not read"),
        }
    }

    // The chain's records read and each held to the link of the one before it, the last to the link checked when the
    // archive was opened: what a server asks of the archive's segments is asked of the chain its root seals.
    fn load_summary(&self) -> Result<Summary, Trouble> {
        let path = self.dir.join("chain");
        let (bytes, whole) = chain_bytes(&path, self.count)?;
        let body = bytes.get(4..4 + whole * RECORD).unwrap_or_default();
        if whole != self.count {
            return damage(format!("{} holds fewer records than it did", path.display()));
        }
        let mut summary = Summary::default();
        let mut before = [0u8; 32];
        for (at, chunk) in body.chunks_exact(RECORD).enumerate() {
            let Some(record) = Record::read(chunk) else {
                return damage(format!("record {} of {} is not a record", at + 1, path.display()));
            };
            if link_of(&before, &chunk[..112]) != record.link {
                return damage(format!("record {} of {} does not follow the one before it", at + 1, path.display()));
            }
            before = record.link;
            summary.add(&self.dir, record).map_err(Trouble::Damage)?;
        }
        if before != self.head {
            return damage(format!("{} is not the chain that was opened", path.display()));
        }
        Ok(summary)
    }

    /// The records, read when they were not: an archive read whole holds them all.
    #[must_use]
    pub fn records(&self) -> &[Record] {
        self.summary().map_or(&[], |summary| &summary.records)
    }

    /// The frame after the last of the archive: where the first segment of `segments/` begins.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.end
    }

    /// The last event the archive held when its segments were archived: an event at or before it is not in
    /// `segments/`.
    #[must_use]
    pub fn archived_until(&self) -> u64 {
        self.last_seq
    }

    /// Each segment, as its last record says it, in order; none when the chain no longer reads.
    #[must_use]
    pub fn segments(&self) -> &[Archived] {
        self.summary().map_or(&[], |summary| &summary.segments)
    }

    /// The segments, or why the chain does not read.
    ///
    /// # Errors
    /// When the chain does not read.
    pub fn all(&self) -> Result<&[Archived], Trouble> {
        Ok(&self.summary()?.segments)
    }

    /// The segment that holds an event, if any did, found by the events each record says its segment held.
    ///
    /// # Errors
    /// When the chain does not read.
    pub fn holding(&self, seq: u64) -> Result<Option<&Archived>, Trouble> {
        let summary = self.summary()?;
        Ok(summary.holding(seq).map(|at| &summary.segments[at]))
    }

    // Whether any event was removed, and the last event of the last segment events were removed from: from the
    // summary when it is read, and otherwise from the kinds of the records alone.
    fn removed_info(&self) -> Result<(bool, u64), Trouble> {
        if let Some(Ok(summary)) = self.summary.get() {
            return Ok((summary.removed_any, summary.removed_last));
        }
        let found = self
            .removed
            .get_or_init(|| scan_removed(&self.dir.join("chain"), self.count).map_err(|err| err.to_string()));
        found.clone().map_err(Trouble::Damage)
    }

    /// Whether events after this one were removed: a checkpoint at it is not read from. One at or after every event
    /// the archive holds is answered without reading the chain; when the chain does not read, it is said to have been.
    #[must_use]
    pub fn removed_after(&self, seq: u64) -> bool {
        if seq >= self.last_seq {
            return false;
        }
        self.removed_info().map_or(true, |(any, last)| any && last > seq)
    }

    /// Whether any event was removed; when the chain does not read, it is said to have been.
    #[must_use]
    pub fn removed_any(&self) -> bool {
        self.removed_info().map_or(true, |(any, _)| any)
    }

    /// The last event and the time of the first of each segment events were removed from.
    ///
    /// # Errors
    /// When the chain does not read.
    pub fn removed(&self) -> Result<Vec<(u64, i64)>, Trouble> {
        Ok(self.all()?.iter().filter(|one| one.removed).map(|one| (one.last_seq, one.first_time)).collect())
    }

    /// The root's word for the archive, `{records, link}`.
    #[must_use]
    pub fn anchor(&self) -> Value {
        skelpy_core::log::event::record(vec![
            ("records", Value::Int(i64::try_from(self.count).unwrap_or(i64::MAX))),
            ("link", Value::text(hex(&self.head))),
        ])
    }

    /// The archive held to what the root says of it: the records it counts are there, and the last of them has its
    /// link. More records are ones whose root a stop did not write.
    ///
    /// # Errors
    /// When the chain was cut back or changed, or a root of format 5 says no archive.
    pub fn check_anchor(&mut self, root: &Value) -> Result<(), Trouble> {
        let (count, link) = anchor_of(root)?.unwrap_or((0, [0; 32]));
        if count > self.count {
            return damage(format!(
                "the root counts {count} records of the archive, and its chain holds {}",
                self.count
            ));
        }
        let held = if count == 0 { [0; 32] } else { self.summary()?.records[count - 1].link };
        if held != link {
            return damage("the archive's chain is not the one the root sealed");
        }
        self.sealed = count;
        Ok(())
    }

    /// What a stop left half done, finished in memory, as the next writer finishes it on the disk, for a log only looked
    /// at: a segment moved into the archive before its record was written, sealed; one a removal wrote again beside
    /// itself, read from there; and one whose files a removal of every frame left, passed over.
    ///
    /// # Errors
    /// When what a stop left does not read.
    pub fn look_finish(&mut self, salt: Option<&[u8]>) -> Result<(), Trouble> {
        let sealed = self.sealed;
        let dir = self.dir.clone();
        let summary = self.summary_mut()?;
        let after: Vec<u64> = summary.records[sealed..].iter().map(|record| record.first).collect();
        for first in after {
            let Some(at) = summary.find(first) else { continue };
            let one = &mut summary.segments[at];
            if one.bytes == 0 {
                one.left = dir.join(name(first, "seg")).exists() || dir.join(name(first, "idx")).exists();
                continue;
            }
            let beside = pending_segment(&dir, first);
            if let Ok(held) = fs::read(&beside)
                && held.len() as u64 == one.bytes
                && sha(&held) == one.hash
            {
                one.path = Some(beside);
            }
        }
        self.seal_moved(salt)
    }

    /// Each segment's file held to its record: there, of its length and its hash, or not there when every frame was
    /// removed. What reads the archive as evidence asks it.
    ///
    /// # Errors
    /// When a file is not what its record says.
    pub fn check_files(&self) -> Result<(), Trouble> {
        for one in self.all()? {
            check_file(&self.dir, one, None)?;
        }
        Ok(())
    }

    // A record appended, linked to the last, and made durable; in a log only looked at, kept in memory.
    fn append(&mut self, mut record: Record) -> Result<(), Trouble> {
        record.link = link_of(&self.head, &record.head());
        if !self.look {
            let path = self.dir.join("chain");
            let mut file = OpenOptions::new().append(true).open(&path)?;
            disk::write(&mut file, &record.bytes())?;
            disk::sync(&file)?;
        }
        // A summary not read yet reads the record from the chain when it is.
        if let Some(Ok(summary)) = self.summary.get_mut() {
            summary.add(&self.dir, record.clone()).map_err(Trouble::Damage)?;
        }
        if let Some(Ok((any, last))) = self.removed.get_mut()
            && record.kind == 2
            && record.kept < record.events
        {
            *any = true;
            *last = (*last).max(record.last_seq);
        }
        if record.kind == 1 {
            self.end = record.first + record.frames;
            if record.events > 0 {
                self.last_seq = self.last_seq.max(record.last_seq);
            }
        }
        self.count += 1;
        self.head = record.link;
        Ok(())
    }

    /// The chain as its records make it: a record cut short at its end, a write a stop cut, cut away; a chain a stop
    /// left with none of its magic, or some, begun again with it.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn trim(&self) -> Result<(), Trouble> {
        let path = self.dir.join("chain");
        let whole = 4 + (self.count * RECORD) as u64;
        let length = match fs::metadata(&path) {
            Ok(meta) => meta.len(),
            Err(err) if err.kind() == io::ErrorKind::NotFound => 0,
            Err(err) => return Err(err.into()),
        };
        if length < 4 {
            disk::write_file(&path, &CHAIN)?;
            sync_dir(&self.dir)?;
        } else if length > whole {
            disk::cut(&path, whole)?;
        }
        Ok(())
    }

    /// What a stop left half done, finished from the records the root did not seal, the only ones a stop can leave
    /// unfinished: a segment whose last record removed every frame deleted, and one written again beside itself that
    /// the record seals put in its place, or what is beside it taken away.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn finish(&mut self, salt: Option<&[u8]>) -> Result<(), Trouble> {
        let tail = std::mem::take(&mut self.tail);
        let mut latest: BTreeMap<u64, &Record> = BTreeMap::new();
        for record in &tail {
            latest.insert(record.first, record);
        }
        for record in latest.values() {
            self.finish_one(record, None, salt)?;
        }
        Ok(())
    }

    // A segment made what its last record says: its files deleted when it removed every frame, or what was written
    // beside it put in its place with its index, when it is what the record seals, and taken away otherwise.
    fn finish_one(&self, record: &Record, index: Option<Vec<u8>>, salt: Option<&[u8]>) -> Result<(), Trouble> {
        let path = self.dir.join(name(record.first, "seg"));
        let beside = pending_segment(&self.dir, record.first);
        let idx = self.dir.join(name(record.first, "idx"));
        if record.bytes == 0 {
            let mut changed = false;
            for gone in [&path, &beside, &idx, &self.dir.join(name(record.first, "find"))] {
                changed |= remove_if_there(gone)?;
            }
            if changed {
                sync_dir(&self.dir)?;
            }
            return Ok(());
        }
        let held = match fs::read(&beside) {
            Ok(held) => held,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.into()),
        };
        if held.len() as u64 == record.bytes && sha(&held) == record.hash {
            // The index goes before the segment and comes back after it, so one out of date is never beside it.
            remove_if_there(&idx)?;
            disk::rename(&beside, &path)?;
            sync_dir(&self.dir.join(PENDING))?;
            sync_dir(&self.dir)?;
            let index = match index {
                Some(index) => index,
                None => index_bytes(&held, record.first, salt)?,
            };
            replace_in_archive(&self.dir, &idx, &index)?;
        } else {
            disk::remove(&beside)?;
            sync_dir(&self.dir.join(PENDING))?;
        }
        Ok(())
    }

    /// What a stop left that no record finishes, taken away: the files of `pending`, written before they took their
    /// place, whose record was never appended. It lists that folder alone, which a log that did not stop holds empty,
    /// and reads none of its files.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn sweep(&self) -> Result<(), Trouble> {
        let pending = self.dir.join(PENDING);
        let entries = match fs::read_dir(&pending) {
            Ok(entries) => entries,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(err.into()),
        };
        let mut changed = false;
        for entry in entries {
            changed |= remove_if_there(&entry?.path())?;
        }
        if changed {
            sync_dir(&pending)?;
        }
        Ok(())
    }

    /// A segment's file and index, moved into the archive by a stop before its record was written, sealed now: each
    /// file whose number follows the archive's end. In a log only looked at, sealed in memory.
    ///
    /// # Errors
    /// When such a file does not read, or the disk refuses.
    pub fn seal_moved(&mut self, salt: Option<&[u8]>) -> Result<(), Trouble> {
        loop {
            let path = self.dir.join(name(self.end, "seg"));
            let bytes = match fs::read(&path) {
                Ok(bytes) => bytes,
                Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
                Err(err) => return Err(err.into()),
            };
            self.seal(self.end, &bytes, None, salt)?;
        }
    }

    /// A segment moved into the archive: its file, its index, and its finder renamed into the folder, and its record,
    /// which was made from its bytes (`record_of`), appended.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn take(&mut self, record: Record, path: &Path, index: &Path) -> Result<(), Trouble> {
        let first = record.first;
        let to = self.dir.join(name(first, "seg"));
        if index.exists() {
            disk::rename(index, &self.dir.join(name(first, "idx")))?;
        }
        // Its finder goes with it: one left behind is only a segment read whole by what looks events up.
        let finder = path.with_extension("find");
        if finder.exists() {
            disk::rename(&finder, &self.dir.join(name(first, "find")))?;
        }
        disk::rename(path, &to)?;
        sync_dir(&self.dir)?;
        if let Some(from) = path.parent() {
            sync_dir(from)?;
        }
        self.append(record)
    }

    // The record of a segment archived, from its bytes, appended.
    fn seal(&mut self, first: u64, bytes: &[u8], frames: Option<u64>, salt: Option<&[u8]>) -> Result<(), Trouble> {
        let record = record_of(first, bytes, frames, salt)?;
        self.append(record)
    }

    // The events of a segment that `remove` says go, removed: the segment held to its record, written again without
    // them beside itself and made durable, the record that says it appended, and the segment put in its place with its
    // index, or deleted when nothing is left. When none goes, what the events kept depend on.
    fn remove_one(
        &mut self,
        first: u64,
        salt: Option<&[u8]>,
        now: i64,
        holds: &dyn Fn(&str) -> bool,
        remove: &mut dyn FnMut(&Value) -> bool,
    ) -> Result<Pass, Trouble> {
        let summary = self.summary()?;
        let Some(at) = summary.find(first) else { return Ok(Pass::Gone) };
        let one = summary.segments[at].clone();
        if one.bytes == 0 {
            return Ok(Pass::Gone);
        }
        let path = self.dir.join(name(first, "seg"));
        let bytes = fs::read(&path)?;
        // A segment is written again only from the bytes its record seals: one changed in the archive is told, as
        // `check_files` tells it, and never sealed anew.
        if bytes.len() as u64 != one.bytes || sha(&bytes) != one.hash {
            return damage(format!("{} is not the segment the archive sealed", path.display()));
        }
        if !is_segment(&bytes, first) {
            return damage(format!("{} is not a segment", path.display()));
        }
        let mut out = bytes[..12].to_vec();
        let mut index = Vec::new();
        let (mut kept, mut gone, mut others) = (0u64, 0u64, 0u64);
        let mut held = Holds::default();
        let mut place = 12;
        while place < bytes.len() {
            let Found::Frame(value, next) = read_frame(&bytes, place, salt) else {
                return damage(format!("unreadable log record at byte {place} of {}", path.display()));
            };
            match seq_of(&value) {
                Some(_) if remove(&value) => gone += 1,
                Some(seq) => {
                    index.extend_from_slice(&seq.to_le_bytes());
                    index.extend_from_slice(&(out.len() as u64).to_le_bytes());
                    out.extend_from_slice(&bytes[place..next]);
                    held.add(&value, now, holds);
                    kept += 1;
                }
                None => {
                    out.extend_from_slice(&bytes[place..next]);
                    others += 1;
                }
            }
            place = next;
        }
        if gone == 0 {
            return Ok(Pass::Kept(held));
        }
        let empty = kept == 0 && others == 0;
        // The segment as it is to be is written beside it and made durable, then its record, then it takes the
        // segment's place: a stop before the record leaves the segment as it was, and one after it is finished when the
        // log is next opened to be written, from the record and what is beside it.
        if empty {
            out.clear();
        } else {
            disk::make_dir(&self.dir.join(PENDING))?;
            disk::write_file(&pending_segment(&self.dir, first), &out)?;
            sync_dir(&self.dir.join(PENDING))?;
        }
        let record = one.removal(kept, &out);
        self.append(record.clone())?;
        self.finish_one(&record, Some(index), salt)?;
        Ok(Pass::Removed)
    }

    /// The events of the archive a retention removes: of each segment whose last event is older than `before` and that
    /// a retention has not looked at since anything it depends on changed, those `remove` says go. A segment from which
    /// nothing is removed is noted in `archive/kept`, with the subjects of the values its events kept still open and the
    /// first end of a day among them, and is looked at again only once one of those keys is no longer held, by `holds`,
    /// the day ends by `now`, or a forget names it; one events were removed from is looked at once more. Whether any
    /// was removed.
    ///
    /// # Errors
    /// When a segment does not read, or the disk refuses.
    pub fn prune(
        &mut self,
        salt: Option<&[u8]>,
        before: i64,
        now: i64,
        holds: &dyn Fn(&str) -> bool,
        remove: &mut dyn FnMut(&Value) -> bool,
    ) -> Result<bool, Trouble> {
        self.retained(now, holds)?;
        let mut retained = self.retained.take().unwrap_or_default();
        // The days that ended.
        let later = retained.by_until.split_off(&now.saturating_add(1));
        for first in std::mem::replace(&mut retained.by_until, later).into_values().flatten() {
            if retained.settled.get(&first).is_some_and(|one| one.holds.until.is_some_and(|until| until <= now)) {
                retained.unsettle(first);
            }
        }
        let due: Vec<(u64, [u8; 32])> = match self.summary() {
            Ok(summary) => {
                // The segments old enough that no retention looked at in this process.
                while let Some(one) = summary.segments.get(retained.cursor).filter(|one| one.last_time < before) {
                    if one.bytes > 0 && !retained.settled.contains_key(&one.first) {
                        retained.pending.insert(one.first);
                    }
                    retained.cursor += 1;
                }
                retained
                    .pending
                    .iter()
                    .filter_map(|first| summary.find(*first).map(|at| &summary.segments[at]))
                    .filter(|one| one.last_time < before)
                    .map(|one| (one.first, one.hash))
                    .collect()
            }
            Err(err) => {
                self.retained = Some(retained);
                return Err(err);
            }
        };
        let mut any = false;
        let mut outcome = Ok(());
        for (first, hash) in due {
            match self.remove_one(first, salt, now, holds, remove) {
                Ok(Pass::Gone) => {
                    retained.pending.remove(&first);
                }
                Ok(Pass::Removed) => any = true,
                Ok(Pass::Kept(held)) => {
                    let settled = Settled { hash, holds: held };
                    if let Err(err) = self.note(&mut retained, first, &settled) {
                        outcome = Err(err);
                    }
                    retained.settle(first, settled);
                }
                Err(err) => {
                    outcome = Err(err);
                    break;
                }
            }
        }
        if outcome.is_ok() && retained.written > 2 * retained.settled.len() + 256 {
            outcome = self.rewrite_kept(&mut retained);
        }
        self.retained = Some(retained);
        outcome.map(|()| any)
    }

    /// The segments whose kept events hold a value of these people, or one of these events, looked at again by the next
    /// retention: a forget's, whose keys go. What a retention knows is read first, when it was not, its keys held to
    /// `holds` and its days to `now`.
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
        let holding: Vec<u64> = {
            let summary = self.summary()?;
            seqs.iter().filter_map(|seq| summary.holding(*seq)).map(|at| summary.segments[at].first).collect()
        };
        self.retained(now, holds)?;
        let Some(retained) = &mut self.retained else { return Ok(()) };
        for person in people {
            for first in retained.by_person.remove(person).unwrap_or_default() {
                if retained
                    .settled
                    .get(&first)
                    .is_some_and(|one| one.holds.subjects.iter().any(|subject| person_of(subject) == person))
                {
                    retained.unsettle(first);
                }
            }
        }
        for first in holding {
            retained.unsettle(first);
            retained.pending.insert(first);
        }
        Ok(())
    }

    // What a retention knows, read from `archive/kept` the first time one runs: each note that is of a segment as it
    // is now, the last for each, and of those whose keys are all held and whose day has not ended. A note cut short at
    // the end, by a stop, is cut away.
    fn retained(&mut self, now: i64, holds: &dyn Fn(&str) -> bool) -> Result<(), Trouble> {
        if self.retained.is_some() {
            return Ok(());
        }
        let path = self.dir.join("kept");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err.into()),
        };
        let summary = self.summary()?;
        let mut retained = Retained::default();
        let mut notes: HashMap<u64, Settled> = HashMap::new();
        let mut place = KEPT.len();
        if bytes.starts_with(&KEPT) {
            while let Found::Frame(value, next) = read_frame(&bytes, place, None) {
                if let Some((first, settled)) = settled_of(&value) {
                    notes.insert(first, settled);
                }
                retained.written += 1;
                place = next;
            }
        }
        for (first, settled) in notes {
            let now_hash = summary.find(first).map(|at| &summary.segments[at]).filter(|one| one.bytes > 0);
            if now_hash.is_none_or(|one| one.hash != settled.hash) {
                continue;
            }
            let ended = settled.holds.until.is_some_and(|until| until <= now);
            if ended || settled.holds.subjects.iter().any(|subject| !holds(subject)) {
                retained.pending.insert(first);
            } else {
                retained.settle(first, settled);
            }
        }
        if !self.look {
            if bytes.len() < KEPT.len() || !bytes.starts_with(&KEPT) {
                replace_in_archive(&self.dir, &path, &KEPT)?;
                retained.written = 0;
                retained.length = KEPT.len() as u64;
            } else {
                if place < bytes.len() {
                    disk::cut(&path, place as u64)?;
                }
                retained.length = place as u64;
            }
        }
        self.retained = Some(retained);
        Ok(())
    }

    // A segment's note appended to `archive/kept`. It is not made durable: one lost is a segment looked at again.
    fn note(&self, retained: &mut Retained, first: u64, settled: &Settled) -> Result<(), Trouble> {
        if self.look {
            return Ok(());
        }
        let mut bytes = Vec::new();
        frame_into(&note_value(first, settled), None, &mut bytes)
            .map_err(|_| Trouble::Damage("a note of the archive too long to write".into()))?;
        let mut file = OpenOptions::new().append(true).open(self.dir.join("kept"))?;
        disk::write(&mut file, &bytes)?;
        retained.written += 1;
        retained.length += bytes.len() as u64;
        Ok(())
    }

    // `archive/kept` written again with only the notes that stand, once most of it is notes that no longer do.
    fn rewrite_kept(&self, retained: &mut Retained) -> Result<(), Trouble> {
        let mut bytes = KEPT.to_vec();
        let mut firsts: Vec<&u64> = retained.settled.keys().collect();
        firsts.sort_unstable();
        for first in firsts {
            frame_into(&note_value(*first, &retained.settled[first]), None, &mut bytes)
                .map_err(|_| Trouble::Damage("a note of the archive too long to write".into()))?;
        }
        replace_in_archive(&self.dir, &self.dir.join("kept"), &bytes)?;
        retained.written = retained.settled.len();
        retained.length = bytes.len() as u64;
        Ok(())
    }

    // The checkpoints of the archive, listed once and then kept as they change.
    fn kept_checkpoints(&mut self) -> Result<&mut Vec<KeptCheckpoint>, Trouble> {
        if self.checkpoints.is_none() {
            self.checkpoints = Some(list_checkpoints(&self.dir)?);
        }
        Ok(self.checkpoints.get_or_insert_with(Vec::new))
    }

    /// The time of the newest checkpoint the archive keeps, its time read with `time_of` when its name does not say it.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn newest_checkpoint_time(&mut self, time_of: &dyn Fn(&Path) -> Option<i64>) -> Result<Option<i64>, Trouble> {
        let kept = self.kept_checkpoints()?;
        let Some(newest) = kept.last_mut() else { return Ok(None) };
        if newest.time.is_none() {
            newest.time = time_of(&newest.path);
        }
        Ok(newest.time)
    }

    /// A checkpoint kept in the archive, under its frame and its time, as the same file: a link to it, since a
    /// checkpoint is never written again where it is, or a copy where the system makes none.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn keep_checkpoint(&mut self, from: &Path, n: u64, time: Option<i64>) -> Result<(), Trouble> {
        if self.kept_checkpoints()?.iter().any(|one| one.n == n) {
            return Ok(());
        }
        let file = match time.filter(|time| *time >= 0) {
            Some(time) => format!("{n:016}.{time:016}.ckp"),
            None => format!("{n:016}.ckp"),
        };
        let to = self.dir.join(&file);
        if disk::link(from, &to).is_err() {
            replace_in_archive(&self.dir, &to, &fs::read(from)?)?;
        }
        sync_dir(&self.dir)?;
        let kept = self.kept_checkpoints()?;
        kept.push(KeptCheckpoint { n, time, path: to });
        kept.sort_by_key(|one| one.n);
        Ok(())
    }

    /// The checkpoints the archive keeps, the oldest first.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn checkpoint_list(&self) -> Result<Vec<KeptCheckpoint>, Trouble> {
        match &self.checkpoints {
            Some(kept) => Ok(kept.clone()),
            None => list_checkpoints(&self.dir),
        }
    }

    /// The files of the checkpoints the archive keeps, the oldest first.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn checkpoint_paths(&self) -> Result<Vec<PathBuf>, Trouble> {
        Ok(self.checkpoint_list()?.into_iter().map(|one| one.path).collect())
    }

    /// The checkpoints of the archive older than the newest one older than `before` deleted: the state at an instant
    /// the log still holds the events of is worked out from that one or a later one. A time a name does not say is read
    /// with `time_of`, once.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn forget_checkpoints(&mut self, before: i64, time_of: &dyn Fn(&Path) -> Option<i64>) -> Result<(), Trouble> {
        let dir = self.dir.clone();
        let kept = self.kept_checkpoints()?;
        let mut older = Vec::new();
        for (at, one) in kept.iter_mut().enumerate() {
            if one.time.is_none() {
                one.time = Some(time_of(&one.path).unwrap_or(i64::MIN));
            }
            if one.time.is_some_and(|time| time < before) {
                older.push(at);
            }
        }
        older.pop();
        if older.is_empty() {
            return Ok(());
        }
        for at in older.iter().rev() {
            let one = kept.remove(*at);
            // As a checkpoint of `checkpoints/` goes: its room is given back a piece at a time.
            if one.path.exists() {
                match disk::remove_in_pieces(&one.path) {
                    Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err.into()),
                    _ => {}
                }
            }
        }
        sync_dir(&dir)?;
        Ok(())
    }
}

// The checkpoints of the archive's folder, by their names: `<n>.ckp`, or `<n>.<time>.ckp`, the oldest first.
fn list_checkpoints(dir: &Path) -> Result<Vec<KeptCheckpoint>, Trouble> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path.extension().is_none_or(|ext| ext != "ckp") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else { continue };
        let (n, time) = stem.split_once('.').map_or((stem, None), |(n, time)| (n, Some(time)));
        let Ok(n) = n.parse::<u64>() else { continue };
        let time = match time.map(str::parse::<i64>) {
            Some(Ok(time)) => Some(time),
            Some(Err(_)) => continue,
            None => None,
        };
        out.push(KeptCheckpoint { n, time, path });
    }
    out.sort_by_key(|one| one.n);
    Ok(out)
}

// A note of `archive/kept`, `{first, hash, subjects, until}`.
fn note_value(first: u64, settled: &Settled) -> Value {
    skelpy_core::log::event::record(vec![
        ("first", Value::Int(i64::try_from(first).unwrap_or(i64::MAX))),
        ("hash", Value::text(hex(&settled.hash))),
        ("subjects", Value::List(settled.holds.subjects.iter().map(|subject| Value::text(subject.as_str())).collect())),
        ("until", settled.holds.until.map_or(Value::None, Value::Int)),
    ])
}

fn settled_of(value: &Value) -> Option<(u64, Settled)> {
    let Some(Value::Int(first)) = value.field("first") else { return None };
    let Some(Value::Text(hash)) = value.field("hash") else { return None };
    let subjects = value
        .field("subjects")?
        .items()
        .iter()
        .map(|subject| match subject {
            Value::Text(subject) => Some(subject.to_string()),
            _ => None,
        })
        .collect::<Option<BTreeSet<String>>>()?;
    let until = match value.field("until") {
        Some(Value::Int(until)) => Some(*until),
        _ => None,
    };
    Some((u64::try_from(*first).ok()?, Settled { hash: unhex(hash)?, holds: Holds { subjects, until } }))
}

// A segment's file held to its record: there, of its length and its hash, read from where it is, or not there when every
// frame was removed and no stop left it. The bytes, when they were read and given, are not read again.
pub(crate) fn check_file(dir: &Path, one: &Archived, read: Option<&[u8]>) -> Result<(), Trouble> {
    let Some(path) = &one.path else {
        let path = dir.join(name(one.first, "seg"));
        if !one.left && path.exists() {
            return damage(format!("{} is there, and the archive removed it", path.display()));
        }
        return Ok(());
    };
    let owned;
    let bytes = if let Some(bytes) = read {
        bytes
    } else {
        owned = fs::read(path).map_err(|err| {
            Trouble::Damage(format!("{} is not there, and the archive holds it: {err}", path.display()))
        })?;
        &owned
    };
    if bytes.len() as u64 != one.bytes || sha(bytes) != one.hash {
        return damage(format!("{} is not the segment the archive sealed", path.display()));
    }
    Ok(())
}

// Whether bytes begin as the segment of a first frame begins.
fn is_segment(bytes: &[u8], first: u64) -> bool {
    bytes.len() >= 12 && bytes.starts_with(&SEGMENT) && u64_at(bytes, 4) == first
}

// The index of a segment's bytes: each event's number and the place of its frame, two `u64`s each.
fn index_bytes(bytes: &[u8], first: u64, salt: Option<&[u8]>) -> Result<Vec<u8>, Trouble> {
    if !is_segment(bytes, first) {
        return damage(format!("the archive's segment at frame {first} is not a segment"));
    }
    let mut out = Vec::new();
    let mut place = 12;
    while place < bytes.len() {
        let Skimmed::Frame(seq, next) = skim_frame(bytes, place, salt) else {
            return damage(format!("unreadable log record at byte {place} of the archive's segment at frame {first}"));
        };
        if let Some(seq) = seq {
            out.extend_from_slice(&seq.to_le_bytes());
            out.extend_from_slice(&(place as u64).to_le_bytes());
        }
        place = next;
    }
    Ok(out)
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

// What a segment holds: its frames, its events, and the number and time of its first and last.
struct Held {
    frames: u64,
    events: u64,
    first: Option<(u64, i64)>,
    last: Option<(u64, i64)>,
}

// What a segment holds, its frames skimmed, and only its first and last event read whole for their times.
fn frames_of(bytes: &[u8], first: u64, salt: Option<&[u8]>) -> Result<Held, Trouble> {
    if !is_segment(bytes, first) {
        return damage(format!("the archive's segment at frame {first} is not a segment"));
    }
    let mut frames = 0;
    let mut events = 0;
    let mut ends: Option<(usize, usize)> = None;
    let mut place = 12;
    while place < bytes.len() {
        let Skimmed::Frame(seq, next) = skim_frame(bytes, place, salt) else {
            return damage(format!("unreadable log record at byte {place} of the segment at frame {first}"));
        };
        if seq.is_some() {
            events += 1;
            ends = Some((ends.map_or(place, |(first, _)| first), place));
        }
        frames += 1;
        place = next;
    }
    if frames == 0 {
        return damage(format!("the segment at frame {first} holds no frame, and a segment archived holds one"));
    }
    // A frame skimmed holds a number; it is an event when it reads as one.
    let event_at = |place: usize| -> Result<Option<(u64, i64)>, Trouble> {
        let Found::Frame(value, _) = read_frame(bytes, place, salt) else {
            return damage(format!("unreadable log record at byte {place} of the segment at frame {first}"));
        };
        let time = match value.field("time") {
            Some(Value::Int(time)) => *time,
            _ => 0,
        };
        Ok(seq_of(&value).map(|seq| (seq, time)))
    };
    let (first_event, last_event) = match ends {
        Some((at, last)) => (event_at(at)?, event_at(last)?),
        None => (None, None),
    };
    // Frames that hold a number and are not events are rare enough to count whole.
    if first_event.is_none() || last_event.is_none() {
        return count_whole(bytes, first, salt, frames);
    }
    Ok(Held { frames, events, first: first_event, last: last_event })
}

// What a segment holds, each frame read whole.
fn count_whole(bytes: &[u8], first: u64, salt: Option<&[u8]>, frames: u64) -> Result<Held, Trouble> {
    let mut events = 0;
    let (mut first_event, mut last_event) = (None, None);
    let mut place = 12;
    while place < bytes.len() {
        let Found::Frame(value, next) = read_frame(bytes, place, salt) else {
            return damage(format!("unreadable log record at byte {place} of the segment at frame {first}"));
        };
        if let Some(seq) = seq_of(&value) {
            let time = match value.field("time") {
                Some(Value::Int(time)) => *time,
                _ => 0,
            };
            events += 1;
            first_event = first_event.or(Some((seq, time)));
            last_event = Some((seq, time));
        }
        place = next;
    }
    Ok(Held { frames, events, first: first_event, last: last_event })
}
