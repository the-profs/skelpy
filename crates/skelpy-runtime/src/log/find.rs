//! What finds the events of a segment without reading them (docs/spec/log.md, "The store"): beside each full segment,
//! its events by who called them and by what they wrote, each a hash of that and the event's number, in the order of
//! the hashes, so `why` and `person` read of a segment only the events that may be theirs, each where its index says.
//!
//! A hash is 64 bits of FNV-1a, so two things may share one: what asks holds each event it is given to what it asked.

use skelpy_core::log::entries::{entries, is_entry_patch};
use skelpy_core::value::Value;
use skelpy_core::value::personal::people_of;
use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::Path;

/// The first bytes of a segment's finder.
pub const FIND: [u8; 4] = *b"SKN1";

/// How many entries a stretch of a finder holds: the head says the hash of the first of each, so a hash is looked for
/// in one stretch, or the few it spans.
pub const STRETCH: usize = 256;

// The magic, the segment's first frame, and how many entries there are.
const HEAD: usize = 20;
const ENTRY: usize = 16;

// A finder of no more bytes than this is read whole.
const READ_WHOLE: u64 = 64 << 10;

fn fnv(kind: u8, parts: &[&str]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    add(kind);
    for (at, part) in parts.iter().enumerate() {
        if at > 0 {
            add(0);
        }
        part.bytes().for_each(&mut add);
    }
    hash
}

/// What finds the events a person called, by the hex of their `Id`.
#[must_use]
pub fn caller(who: &str) -> u64 {
    fnv(b'c', &[who])
}

/// What finds the events that wrote a name, whole or by its rows, by the name the event holds.
#[must_use]
pub fn wrote(name: &str) -> u64 {
    fnv(b'w', &[name])
}

/// What finds the events that wrote a name whole, and not by its rows.
#[must_use]
pub fn whole(name: &str) -> u64 {
    fnv(b'W', &[name])
}

/// What finds the events that wrote a row of a collection, by the row's `id` as `why` names it, or an entry of a map or a
/// set, by its key as it is shown.
#[must_use]
pub fn row(name: &str, id: &str) -> u64 {
    fnv(b'r', &[name, id])
}

/// What finds the events that hold a value of a person, by the hex of their `Id`: one sealed as theirs, or as several
/// people's of whom they are one.
#[must_use]
pub fn person(who: &str) -> u64 {
    fnv(b'p', &[who])
}

/// What finds an event, from its frame as the log holds it: who called it, each person whose values it holds, each name
/// it wrote, and each row or entry it wrote, or the name written whole when its rows are not all named by an `id` that
/// holds nothing of a person's. None for a frame that is not an event.
#[must_use]
pub fn terms_of(frame: &Value) -> Vec<u64> {
    let Some(caller) = frame.field("caller") else { return terms(None, &[], frame.field("writes")) };
    let people = std::cell::RefCell::new(Vec::new());
    let _ = frame.any(&|item| {
        if let Value::Locked(locked) = item {
            people.borrow_mut().push(locked.subject.clone());
        }
        false
    });
    terms(Some(caller), &people.into_inner(), frame.field("writes"))
}

/// What finds an event, as `terms_of` says, from what the event holds before it is a frame: who called it, whose each
/// sealed value written of it is, as the value says it, and what it wrote, with the people's values in it sealed or
/// not yet.
#[must_use]
pub fn terms(called_by: Option<&Value>, people: &[Value], writes: Option<&Value>) -> Vec<u64> {
    let mut out = Vec::new();
    if let Some(called_by) = called_by {
        out.push(caller(&called_by.key()));
        out.extend(people.iter().flat_map(people_of).map(|one| person(&one.key())));
    }
    if let Some(Value::Rec(writes)) = writes {
        for (name, written) in writes.iter() {
            out.push(wrote(name));
            if is_entry_patch(written) {
                out.extend(entries(written).map(|(key, _, _)| row(name, &key.show())));
                continue;
            }
            let Some(Value::List(rows)) = written.field("rows") else {
                out.push(whole(name));
                continue;
            };
            // An id that is a person's is sealed in the frame, and names no row there.
            let theirs = |inner: &Value| matches!(inner, Value::Locked(_) | Value::Personal(_) | Value::Forgotten);
            for patch in rows.iter() {
                match patch.field("id") {
                    Some(id) if !id.any(&theirs) => out.push(row(name, &id.key())),
                    _ => out.push(whole(name)),
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The bytes of a segment's finder: its magic, the segment's first frame and how many entries there are, two `u64`s,
/// the hash of the first entry of each stretch, and then each entry, its hash and its event, two `u64`s, in their
/// order.
#[must_use]
pub fn finder_bytes(first: u64, mut entries: Vec<(u64, u64)>) -> Vec<u8> {
    entries.sort_unstable();
    entries.dedup();
    let fences = entries.len().div_ceil(STRETCH);
    let mut bytes = Vec::with_capacity(HEAD + fences * 8 + entries.len() * ENTRY);
    bytes.extend_from_slice(&FIND);
    bytes.extend_from_slice(&first.to_le_bytes());
    bytes.extend_from_slice(&(entries.len() as u64).to_le_bytes());
    for stretch in entries.chunks(STRETCH) {
        bytes.extend_from_slice(&stretch[0].0.to_le_bytes());
    }
    for (hash, seq) in &entries {
        bytes.extend_from_slice(&hash.to_le_bytes());
        bytes.extend_from_slice(&seq.to_le_bytes());
    }
    bytes
}

fn u64_at(bytes: &[u8], at: usize) -> u64 {
    let mut eight = [0; 8];
    eight.copy_from_slice(&bytes[at..at + 8]);
    u64::from_le_bytes(eight)
}

/// A segment's finder, opened: its head read, and its entries read a stretch at a time, or whole when it is small.
pub struct Finder {
    file: File,
    count: usize,
    fences: Vec<u64>,
    // Where the entries begin in the file, and all of them when the file was read whole.
    start: u64,
    entries: Option<Vec<u8>>,
}

impl Finder {
    /// The finder of the segment of this first frame, at its path; none when it is not there, is of another segment,
    /// or is not whole, when the segment is read instead.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn open(path: &Path, first: u64) -> io::Result<Option<Finder>> {
        let mut file = match File::open(path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(err),
        };
        let length = file.metadata()?.len();
        if length < HEAD as u64 {
            return Ok(None);
        }
        let small = length <= READ_WHOLE;
        let mut head = vec![0u8; if small { usize::try_from(length).unwrap_or(HEAD) } else { HEAD }];
        file.read_exact(&mut head)?;
        if head[..4] != FIND || u64_at(&head, 4) != first {
            return Ok(None);
        }
        let Ok(count) = usize::try_from(u64_at(&head, 12)) else { return Ok(None) };
        let fences = count.div_ceil(STRETCH);
        let start = (HEAD + fences * 8) as u64;
        if length != start + (count * ENTRY) as u64 {
            return Ok(None);
        }
        let fence_bytes = if small {
            head[HEAD..HEAD + fences * 8].to_vec()
        } else {
            let mut bytes = vec![0u8; fences * 8];
            file.read_exact(&mut bytes)?;
            bytes
        };
        let fences = fence_bytes.chunks_exact(8).map(|eight| u64_at(eight, 0)).collect();
        let entries = small.then(|| head[HEAD + count.div_ceil(STRETCH) * 8..].to_vec());
        Ok(Some(Finder { file, count, fences, start, entries }))
    }

    /// The events any of these hashes finds, in order, each once.
    ///
    /// # Errors
    /// When the disk refuses.
    pub fn seqs(&mut self, hashes: &[u64]) -> io::Result<Vec<u64>> {
        let mut out = Vec::new();
        for hash in hashes {
            // The stretches that may hold it: from the last that begins before it to the last that begins at it.
            let from = self.fences.partition_point(|fence| fence < hash).saturating_sub(1);
            let to = self.fences.partition_point(|fence| fence <= hash);
            if to == 0 {
                continue;
            }
            let (low, high) = (from * STRETCH, (to * STRETCH).min(self.count));
            let read;
            let bytes: &[u8] = if let Some(entries) = &self.entries {
                &entries[low * ENTRY..high * ENTRY]
            } else {
                let mut stretch = vec![0u8; (high - low) * ENTRY];
                self.file.seek(SeekFrom::Start(self.start + (low * ENTRY) as u64))?;
                self.file.read_exact(&mut stretch)?;
                read = stretch;
                &read
            };
            let entries: Vec<(u64, u64)> =
                bytes.chunks_exact(ENTRY).map(|entry| (u64_at(entry, 0), u64_at(entry, 8))).collect();
            let at = entries.partition_point(|(held, _)| held < hash);
            out.extend(entries[at..].iter().take_while(|(held, _)| held == hash).map(|(_, seq)| *seq));
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finder_finds_each_event_by_its_hash_across_its_stretches() {
        let dir = std::env::temp_dir().join(format!("skelpy-finder-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        // Many entries of one hash, which span stretches, among others, and a file too large to be read whole.
        let mut entries: Vec<(u64, u64)> = (0..10_000u64).map(|seq| (seq % 97, seq)).collect();
        entries.extend((0..1000u64).map(|seq| (50, 100_000 + seq)));
        let path = dir.join("a.find");
        std::fs::write(&path, finder_bytes(12, entries.clone())).expect("written");
        let mut finder = Finder::open(&path, 12).expect("read").expect("a finder");
        assert!(finder.entries.is_none(), "read a stretch at a time");
        let mut want: Vec<u64> = entries.iter().filter(|(hash, _)| *hash == 50 || *hash == 3).map(|e| e.1).collect();
        want.sort_unstable();
        assert_eq!(finder.seqs(&[50, 3]).expect("found"), want);
        assert_eq!(finder.seqs(&[1000]).expect("found"), Vec::<u64>::new());
        assert!(Finder::open(&path, 13).expect("read").is_none(), "of another segment");
        std::fs::write(&path, finder_bytes(12, vec![(5, 1), (5, 2), (9, 3)])).expect("written");
        let mut small = Finder::open(&path, 12).expect("read").expect("a finder");
        assert_eq!(small.seqs(&[5]).expect("found"), vec![1, 2]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
