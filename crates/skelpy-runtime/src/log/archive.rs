//! The archive of a store ([the log](../../../../docs/spec/log.md#the-archive)): the segments that came before the
//! checkpoints a server opens from, moved out of `segments/` whole, each sealed in a chain of records, the hash of its
//! file and the link of the record before it, whose last link the root holds. A retention the program declares removes
//! from them the events that hold nothing of a person's that still opens, and the chain says it.

use super::store::{SEGMENT, Trouble};
use crate::disk::{replace_file, sync_dir};
use skelpy_core::hash::Sha256;
use skelpy_core::log::frame::{Found, read_frame};
use skelpy_core::value::Value;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

/// The first bytes of the chain.
pub const CHAIN: [u8; 4] = *b"SKA1";
/// How many bytes a record of the chain takes.
pub const RECORD: usize = 144;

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

    fn read(bytes: &[u8]) -> Record {
        let u = |at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"));
        let i = |at: usize| i64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight bytes"));
        Record {
            kind: bytes[0],
            first: u(8),
            frames: u(16),
            first_seq: u(24),
            last_seq: u(32),
            first_time: i(40),
            last_time: i(48),
            events: u(56),
            kept: u(64),
            bytes: u(72),
            hash: bytes[80..112].try_into().expect("32 bytes"),
            link: bytes[112..144].try_into().expect("32 bytes"),
        }
    }
}

// The link of a record after the link before it.
fn link_of(before: &[u8; 32], head: &[u8]) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(before);
    hash.update(head);
    hash.finish()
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
    /// The number of its first frame, and how many it held.
    pub first: u64,
    /// How many frames it held.
    pub frames: u64,
    /// Its file, when it has one.
    pub path: Option<PathBuf>,
    /// Its events when it was archived, the first and the last.
    pub first_seq: u64,
    /// Its last event when it was archived.
    pub last_seq: u64,
    /// The time of its last event when it was archived.
    pub last_time: i64,
    /// Whether events were removed from it.
    pub removed: bool,
}

/// The archive of a store.
#[derive(Clone, Debug)]
pub struct Archive {
    dir: PathBuf,
    records: Vec<Record>,
}

fn damage<T>(why: impl Into<String>) -> Result<T, Trouble> {
    Err(Trouble::Damage(why.into()))
}

fn name(first: u64, ext: &str) -> String {
    format!("{first:016}.{ext}")
}

// Bytes written to a file and made durable, not yet in anyone's place.
fn write_durably(path: &Path, bytes: &[u8]) -> Result<(), Trouble> {
    let mut file = fs::File::create(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

impl Archive {
    /// The archive of a store's folder, its chain read and its links checked; none when it has none.
    ///
    /// # Errors
    /// When its chain is damaged, or the disk refuses.
    pub fn read(store: &Path) -> Result<Option<Archive>, Trouble> {
        let dir = store.join("archive");
        if !dir.is_dir() {
            return Ok(None);
        }
        let path = dir.join("chain");
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(err) => return Err(err.into()),
        };
        if !bytes.is_empty() && !bytes.starts_with(&CHAIN) {
            return damage(format!("{} is not a chain", path.display()));
        }
        let body = bytes.get(4..).unwrap_or_default();
        let whole = body.len() / RECORD * RECORD;
        let mut records = Vec::new();
        let mut before = [0u8; 32];
        for chunk in body[..whole].chunks(RECORD) {
            let record = Record::read(chunk);
            if !matches!(record.kind, 1 | 2) || chunk[1..8].iter().any(|byte| *byte != 0) {
                return damage(format!("record {} of {} is not a record", records.len() + 1, path.display()));
            }
            if link_of(&before, &chunk[..112]) != record.link {
                return damage(format!(
                    "record {} of {} does not follow the one before it",
                    records.len() + 1,
                    path.display()
                ));
            }
            before = record.link;
            records.push(record);
        }
        let archive = Archive { dir, records };
        archive.check_order()?;
        Ok(Some(archive))
    }

    // Each segment after the one before it, the first at frame 1, and events removed only from one archived.
    fn check_order(&self) -> Result<(), Trouble> {
        let mut next = 1;
        let mut archived: Vec<&Record> = Vec::new();
        for record in &self.records {
            if record.kind == 1 {
                if record.first != next {
                    return damage(format!(
                        "the archive's segment at frame {} follows frame {}",
                        record.first,
                        next - 1
                    ));
                }
                next = record.first + record.frames;
                archived.push(record);
            } else {
                let Some(was) = archived.iter().find(|one| one.first == record.first) else {
                    return damage(format!(
                        "the archive removes events from frame {}, which it did not archive",
                        record.first
                    ));
                };
                if was.frames != record.frames || was.events != record.events || record.kept > record.events {
                    return damage(format!("the archive's record of frame {} does not fit its segment", record.first));
                }
            }
        }
        Ok(())
    }

    /// An archive made in a store's folder, with no record yet.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn create(store: &Path) -> Result<Archive, Trouble> {
        let dir = store.join("archive");
        fs::create_dir_all(&dir)?;
        sync_dir(store)?;
        Ok(Archive { dir, records: Vec::new() })
    }

    /// The folder.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// How many records the chain holds, and the link of the last.
    #[must_use]
    pub fn head(&self) -> (usize, [u8; 32]) {
        (self.records.len(), self.records.last().map_or([0; 32], |record| record.link))
    }

    /// The records.
    #[must_use]
    pub fn records(&self) -> &[Record] {
        &self.records
    }

    /// The frame after the last of the archive: where the first segment of `segments/` begins.
    #[must_use]
    pub fn end(&self) -> u64 {
        self.records.iter().rfind(|record| record.kind == 1).map_or(1, |record| record.first + record.frames)
    }

    /// Each segment, as its last record says it, in order.
    #[must_use]
    pub fn segments(&self) -> Vec<Archived> {
        let mut out: Vec<Archived> = Vec::new();
        for record in &self.records {
            let path = (record.bytes > 0).then(|| self.dir.join(name(record.first, "seg")));
            let removed = record.kept < record.events;
            match out.iter_mut().find(|one| one.first == record.first) {
                Some(one) => {
                    one.path = path;
                    one.removed |= removed;
                }
                None => out.push(Archived {
                    first: record.first,
                    frames: record.frames,
                    path,
                    first_seq: record.first_seq,
                    last_seq: record.last_seq,
                    last_time: record.last_time,
                    removed,
                }),
            }
        }
        out
    }

    /// Whether events after this one were removed: a checkpoint at it is not read from.
    #[must_use]
    pub fn removed_after(&self, seq: u64) -> bool {
        self.segments().iter().any(|one| one.removed && one.last_seq > seq)
    }

    /// Whether any event was removed.
    #[must_use]
    pub fn removed_any(&self) -> bool {
        self.records.iter().any(|record| record.kept < record.events)
    }

    /// The root's word for the archive, `{records, link}`.
    #[must_use]
    pub fn anchor(&self) -> Value {
        let (records, link) = self.head();
        skelpy_core::log::event::record(vec![
            ("records", Value::Int(i64::try_from(records).unwrap_or(i64::MAX))),
            ("link", Value::text(skelpy_core::value::hex(&link))),
        ])
    }

    /// The archive held to what the root says of it: the records it counts are there, and the last of them has its
    /// link. More records are ones whose root a stop did not write.
    ///
    /// # Errors
    /// When the chain was cut back or changed.
    pub fn check_anchor(&self, root: &Value) -> Result<(), Trouble> {
        // A root that says no archive is one a stop did not write after the archive's first records.
        let Some(anchor) = root.field("archive") else { return Ok(()) };
        let count = match anchor.field("records") {
            Some(Value::Int(count)) => usize::try_from(*count).unwrap_or(usize::MAX),
            _ => return damage("the root's archive says no records"),
        };
        let link = match anchor.field("link") {
            Some(Value::Text(link)) => link.to_string(),
            _ => return damage("the root's archive says no link"),
        };
        if count > self.records.len() {
            return damage(format!(
                "the root counts {count} records of the archive, and its chain holds {}",
                self.records.len()
            ));
        }
        let held = if count == 0 { [0; 32] } else { self.records[count - 1].link };
        if skelpy_core::value::hex(&held) != link {
            return damage("the archive's chain is not the one the root sealed");
        }
        Ok(())
    }

    /// Each segment's file held to its record: there, of its length and its hash, or not there when every frame was
    /// removed. What reads the archive as evidence asks it; a server opening the log does not read it.
    ///
    /// # Errors
    /// When a file is not what its record says.
    pub fn check_files(&self) -> Result<(), Trouble> {
        for record in self.latest() {
            let path = self.dir.join(name(record.first, "seg"));
            if record.bytes == 0 {
                if path.exists() {
                    return damage(format!("{} is there, and the archive removed it", path.display()));
                }
                continue;
            }
            let bytes = fs::read(&path).map_err(|err| {
                Trouble::Damage(format!("{} is not there, and the archive holds it: {err}", path.display()))
            })?;
            if bytes.len() as u64 != record.bytes || sha(&bytes) != record.hash {
                return damage(format!("{} is not the segment the archive sealed", path.display()));
            }
        }
        Ok(())
    }

    // The last record of each segment, in order.
    fn latest(&self) -> Vec<&Record> {
        let mut out: Vec<&Record> = Vec::new();
        for record in &self.records {
            match out.iter_mut().find(|one| one.first == record.first) {
                Some(one) => *one = record,
                None => out.push(record),
            }
        }
        out
    }

    // A record appended, linked to the last, and made durable.
    fn append(&mut self, mut record: Record) -> Result<(), Trouble> {
        let (_, before) = self.head();
        record.link = link_of(&before, &record.head());
        let path = self.dir.join("chain");
        let fresh = !path.exists();
        let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
        if fresh {
            file.write_all(&CHAIN)?;
        }
        file.write_all(&record.bytes())?;
        file.sync_all()?;
        if fresh {
            sync_dir(&self.dir)?;
        }
        self.records.push(record);
        Ok(())
    }

    /// A record cut short at the end of the chain, a write a stop cut, cut away.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn trim(&self) -> Result<(), Trouble> {
        let path = self.dir.join("chain");
        let Ok(meta) = fs::metadata(&path) else { return Ok(()) };
        let whole = 4 + (self.records.len() * RECORD) as u64;
        if meta.len() > whole {
            let file = OpenOptions::new().write(true).open(&path)?;
            file.set_len(if self.records.is_empty() { 0 } else { whole })?;
            file.sync_all()?;
        }
        Ok(())
    }

    /// A segment's file and index, moved into the archive by a stop before its record was written, sealed now: each
    /// file whose number follows the archive's end.
    ///
    /// # Errors
    /// When such a file does not read, or the disk refuses.
    pub fn seal_moved(&mut self, salt: Option<&[u8]>) -> Result<(), Trouble> {
        loop {
            let path = self.dir.join(name(self.end(), "seg"));
            if !path.exists() {
                return Ok(());
            }
            let bytes = fs::read(&path)?;
            self.seal(self.end(), &bytes, salt)?;
        }
    }

    /// A segment moved into the archive: its file and its index renamed into the folder, and its record appended.
    ///
    /// # Errors
    /// When its file does not read, or the disk refuses.
    pub fn take(&mut self, first: u64, path: &Path, index: &Path, salt: Option<&[u8]>) -> Result<(), Trouble> {
        let bytes = fs::read(path)?;
        let to = self.dir.join(name(first, "seg"));
        if index.exists() {
            fs::rename(index, self.dir.join(name(first, "idx")))?;
        }
        fs::rename(path, &to)?;
        sync_dir(&self.dir)?;
        if let Some(from) = path.parent() {
            sync_dir(from)?;
        }
        self.seal(first, &bytes, salt)
    }

    // The record of a segment archived, from its bytes.
    fn seal(&mut self, first: u64, bytes: &[u8], salt: Option<&[u8]>) -> Result<(), Trouble> {
        let (frames, events) = frames_of(bytes, first, salt)?;
        let times: Vec<(u64, i64)> = events;
        let record = Record {
            kind: 1,
            first,
            frames,
            first_seq: times.first().map_or(0, |(seq, _)| *seq),
            last_seq: times.last().map_or(0, |(seq, _)| *seq),
            first_time: times.first().map_or(0, |(_, time)| *time),
            last_time: times.last().map_or(0, |(_, time)| *time),
            events: times.len() as u64,
            kept: times.len() as u64,
            bytes: bytes.len() as u64,
            hash: sha(bytes),
            link: [0; 32],
        };
        self.append(record)
    }

    /// The events of a segment of the archive that `remove` says go, removed: the segment written again without them,
    /// with its index, or deleted when nothing is left, and the record that says it appended. Whether any was.
    ///
    /// # Errors
    /// When the segment does not read, or the disk refuses.
    pub fn remove(
        &mut self,
        first: u64,
        salt: Option<&[u8]>,
        remove: &mut dyn FnMut(&Value) -> bool,
    ) -> Result<bool, Trouble> {
        let Some(last) = self.latest().into_iter().find(|record| record.first == first).cloned() else {
            return Ok(false);
        };
        if last.bytes == 0 {
            return Ok(false);
        }
        let path = self.dir.join(name(first, "seg"));
        let bytes = fs::read(&path)?;
        let mut out = bytes[..12].to_vec();
        let mut index = Vec::new();
        let mut kept = 0u64;
        let mut gone = 0u64;
        let mut others = 0u64;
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
            return Ok(false);
        }
        let empty = kept == 0 && others == 0;
        // The segment as it is to be is written beside it and made durable, then its record, then it takes the
        // segment's place: a stop before the record leaves the segment as it was, and one after it is finished when the
        // log is next opened to be written, from the record and what is beside it.
        let beside = self.dir.join(name(first, "seg.tmp"));
        if !empty {
            write_durably(&beside, &out)?;
            sync_dir(&self.dir)?;
        }
        let record = Record {
            kind: 2,
            kept,
            bytes: if empty { 0 } else { out.len() as u64 },
            hash: if empty { sha(&[]) } else { sha(&out) },
            link: [0; 32],
            ..last
        };
        self.append(record)?;
        self.finish(salt)?;
        if !empty {
            replace_file(&self.dir.join(name(first, "idx")), &index)?;
        }
        Ok(true)
    }

    /// What a stop left half done, finished from the records: a segment whose last record removed every frame deleted,
    /// one written again beside itself that the record seals put in its place, and what is beside a segment that no
    /// record seals taken away.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn finish(&self, salt: Option<&[u8]>) -> Result<(), Trouble> {
        let mut changed = false;
        for record in self.latest() {
            let path = self.dir.join(name(record.first, "seg"));
            let beside = self.dir.join(name(record.first, "seg.tmp"));
            let idx = self.dir.join(name(record.first, "idx"));
            if record.bytes == 0 {
                for gone in [&path, &beside, &idx] {
                    if gone.exists() {
                        fs::remove_file(gone)?;
                        changed = true;
                    }
                }
                continue;
            }
            if !beside.exists() {
                continue;
            }
            let held = fs::read(&beside)?;
            if held.len() as u64 == record.bytes && sha(&held) == record.hash {
                if idx.exists() {
                    fs::remove_file(&idx)?;
                }
                fs::rename(&beside, &path)?;
                replace_file(&idx, &index_bytes(&held, salt)?)?;
            } else {
                fs::remove_file(&beside)?;
            }
            changed = true;
        }
        // Any other file a stop left half written has no record to finish it: it goes.
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("tmp")) {
                fs::remove_file(&path)?;
                changed = true;
            }
        }
        if changed {
            sync_dir(&self.dir)?;
        }
        Ok(())
    }

    /// A checkpoint's file copied into the archive, as it is, unless it is there.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn keep_checkpoint(&self, from: &Path) -> Result<(), Trouble> {
        let Some(file) = from.file_name() else { return Ok(()) };
        let to = self.dir.join(file);
        if !to.exists() {
            replace_file(&to, &fs::read(from)?)?;
        }
        Ok(())
    }

    /// The checkpoints the archive keeps, the oldest first.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn checkpoint_paths(&self) -> Result<Vec<PathBuf>, Trouble> {
        let mut paths = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|ext| ext == "ckp") {
                paths.push(path);
            }
        }
        paths.sort();
        Ok(paths)
    }
}

// The index of a segment's bytes: each event's number and the place of its frame, two `u64`s each.
fn index_bytes(bytes: &[u8], salt: Option<&[u8]>) -> Result<Vec<u8>, Trouble> {
    let mut out = Vec::new();
    let mut place = 12;
    while place < bytes.len() {
        let Found::Frame(value, next) = read_frame(bytes, place, salt) else {
            return damage(format!("unreadable log record at byte {place} of a segment of the archive"));
        };
        if let Some(seq) = seq_of(&value) {
            out.extend_from_slice(&seq.to_le_bytes());
            out.extend_from_slice(&(place as u64).to_le_bytes());
        }
        place = next;
    }
    Ok(out)
}

// The event a frame holds, by its number; none for a frame that is not an event.
fn seq_of(value: &Value) -> Option<u64> {
    if !skelpy_core::log::frame::frame_kind(value).is_empty() {
        return None;
    }
    match value.field("seq") {
        Some(Value::Int(seq)) => u64::try_from(*seq).ok(),
        _ => None,
    }
}

// How many frames a segment holds, and each event's number and time.
fn frames_of(bytes: &[u8], first: u64, salt: Option<&[u8]>) -> Result<(u64, Vec<(u64, i64)>), Trouble> {
    if !bytes.starts_with(&SEGMENT)
        || bytes.len() < 12
        || u64::from_le_bytes(bytes[4..12].try_into().expect("8")) != first
    {
        return damage(format!("the archive's segment at frame {first} is not a segment"));
    }
    let mut frames = 0;
    let mut events = Vec::new();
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
            events.push((seq, time));
        }
        frames += 1;
        place = next;
    }
    Ok((frames, events))
}
