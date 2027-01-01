//! One event read from a segment: where the index beside the segment says it is, its frame read alone at that place,
//! and the files a store keeps open to read them
//! ([design](../../../../docs/design/disk.md#what-a-read-of-one-event-costs)).

use super::store::{Trouble, damage, u64_at};
use crate::disk;
use skelpy_core::log::frame::{Found, frame_length, read_frame};
use skelpy_core::value::Value;
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// How many segments a store keeps the files of open at once, two files each: those it read an event from last. A
/// store reads where its callers ask, which is mostly among its latest events, and a process has a few hundred files
/// to give to everything it does.
pub(super) const KEPT: usize = 32;

// A frame up to this long is read with what lies before the next event, in one read; a longer one, and one whose next
// event is not known, by its length first. One longer than this is held to the length of its file before room is made
// for it.
const LONG_FRAME: usize = 64 << 10;

/// Where an index says an event is.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// In a segment before: every event of the index comes after it, or it holds none.
    Before,
    /// At this place of the segment, and the place of the event after it, when the index says one.
    At(u64, Option<u64>),
    /// Nowhere, though it is not before the first: the event was removed from the segment, or comes after its last.
    Absent,
}

/// Where an index that was read whole says an event is.
pub(super) fn place_among(index: &[(u64, u64)], seq: u64) -> Place {
    match index.binary_search_by_key(&seq, |(held, _)| *held) {
        Ok(found) => Place::At(index[found].1, index.get(found + 1).map(|(_, place)| *place)),
        Err(0) => Place::Before,
        Err(_) => Place::Absent,
    }
}

/// The index of a full segment, open: how many events it says, and the first of them, which every read asks of.
pub(super) struct Indexed {
    file: File,
    entries: u64,
    // The first event and its place; of an index that says none, nothing.
    first: (u64, u64),
}

impl Indexed {
    /// The index at a path, opened.
    ///
    /// # Errors
    /// When it is not there or does not read, or is not an index.
    pub(super) fn open(path: &Path) -> Result<Indexed, Trouble> {
        let file = File::open(path)?;
        let length = file.metadata()?.len();
        if length % 16 != 0 {
            return damage(format!("{} is not an index", path.display()));
        }
        let mut index = Indexed { file, entries: length / 16, first: (0, 0) };
        if index.entries > 0 {
            index.first = index.entry(0)?.0;
        }
        Ok(index)
    }

    /// The first event it says, when it says any.
    pub(super) fn first(&self) -> Option<u64> {
        (self.entries > 0).then_some(self.first.0)
    }

    // The entry at a place and, when one follows it, the place that one says: the two lie together, and are read
    // together.
    fn entry(&self, at: u64) -> io::Result<((u64, u64), Option<u64>)> {
        let mut pair = [0u8; 32];
        let held = if at + 1 < self.entries { 32 } else { 16 };
        disk::read_at(&self.file, at * 16, &mut pair[..held])?;
        Ok(((u64_at(&pair, 0), u64_at(&pair, 8)), (held == 32).then(|| u64_at(&pair, 24))))
    }

    /// Where it says an event is, by the few of its entries that tell: the one as many after the first as the event
    /// is after the first event, which is the event's wherever none was removed before it, and otherwise those a
    /// search between the two looks at.
    ///
    /// # Errors
    /// When it does not read.
    pub(super) fn place(&self, seq: u64) -> Result<Place, Trouble> {
        if self.entries == 0 || seq < self.first.0 {
            return Ok(Place::Before);
        }
        let mut high = (seq - self.first.0).min(self.entries - 1);
        let ((held, place), next) = self.entry(high)?;
        if held <= seq {
            return Ok(if held == seq { Place::At(place, next) } else { Place::Absent });
        }
        // Events were removed before it: it is after the first entry and before this one, if it is there.
        let mut low = 1;
        while low < high {
            let middle = low + (high - low) / 2;
            let ((held, place), next) = self.entry(middle)?;
            match held.cmp(&seq) {
                std::cmp::Ordering::Equal => return Ok(Place::At(place, next)),
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
            }
        }
        Ok(Place::Absent)
    }
}

/// The frame at a place of a segment's file that is open, read alone; none when it is not one, or the file ends before
/// it does. With the place of the event after it, the frame is read in one read with what lies between the two, a few
/// frames that are no events; without, by its length and then its bytes.
///
/// # Errors
/// What the disk said.
pub(super) fn frame_in(
    file: &File,
    place: u64,
    next: Option<u64>,
    salt: Option<&[u8]>,
) -> Result<Option<Value>, Trouble> {
    // Whether the file held the bytes asked for: one that ends before them holds no frame there.
    let read = |at: u64, bytes: &mut [u8]| match disk::read_at(file, at, bytes) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(err) => Err(err),
    };
    let ahead = next.and_then(|next| next.checked_sub(place)).and_then(|room| usize::try_from(room).ok());
    let mut bytes = vec![0u8; ahead.filter(|room| (8..=LONG_FRAME).contains(room)).unwrap_or(4)];
    if !read(place, &mut bytes)? {
        // The file ends before the place said to follow, as an index a stop left out of date says: the frame is read
        // by its length.
        if bytes.len() == 4 {
            return Ok(None);
        }
        bytes.truncate(4);
        if !read(place, &mut bytes)? {
            return Ok(None);
        }
    }
    let size = frame_length(&bytes, 0).unwrap_or(0);
    if bytes.len() < 8 + size {
        // A place that is not a frame's may say any length, and room is not made for one its file does not hold.
        if size > LONG_FRAME && place + 8 + size as u64 > file.metadata()?.len() {
            return Ok(None);
        }
        let had = bytes.len();
        bytes.resize(8 + size, 0);
        if !read(place + had as u64, &mut bytes[had..])? {
            return Ok(None);
        }
    }
    Ok(match read_frame(&bytes, 0, salt) {
        Found::Frame(value, _) => Some(value),
        _ => None,
    })
}

/// The files of a segment to read one event from, each opened when it is first asked for: the segment's, and the
/// index's beside it.
pub(super) struct Reads {
    path: PathBuf,
    segment: OnceLock<File>,
    index: OnceLock<Indexed>,
}

impl Reads {
    /// Those of the segment at a path, none open yet.
    pub(super) fn of(path: &Path) -> Reads {
        Reads { path: path.to_path_buf(), segment: OnceLock::new(), index: OnceLock::new() }
    }

    /// The segment's file.
    ///
    /// # Errors
    /// When it does not open.
    pub(super) fn segment(&self) -> io::Result<&File> {
        if let Some(file) = self.segment.get() {
            return Ok(file);
        }
        let file = File::open(&self.path)?;
        Ok(self.segment.get_or_init(|| file))
    }

    /// The index beside the segment, when it is open already.
    pub(super) fn indexed(&self) -> Option<&Indexed> {
        self.index.get()
    }

    /// The index beside the segment.
    ///
    /// # Errors
    /// As `Indexed::open`.
    pub(super) fn index(&self) -> Result<&Indexed, Trouble> {
        if let Some(index) = self.index.get() {
            return Ok(index);
        }
        let index = Indexed::open(&self.path.with_extension("idx"))?;
        Ok(self.index.get_or_init(|| index))
    }
}

/// The files a store keeps open, those of the segments it read an event from last, up to `KEPT` of them. Opening a
/// file and closing it costs more than reading a frame from it, so a store that reads many events from a segment opens
/// it once. Only the store that writes a log keeps them: it alone moves a segment or writes an index again, and lets
/// go of the files of that segment before it does. What only looks at a log opens what is there at each read, since
/// the server whose log it is may have moved or replaced it.
#[derive(Default)]
pub(super) struct Kept {
    // Each by the first frame of its segment, the one asked for last at the end.
    open: Mutex<Vec<(u64, Arc<Reads>)>>,
}

impl Kept {
    /// The files of a segment, by its first frame and its path: those kept, or new ones, kept from now in the place of
    /// those asked for longest ago.
    pub(super) fn of(&self, first: u64, path: &Path) -> Arc<Reads> {
        let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
        let held = |(held, reads): &(u64, Arc<Reads>)| *held == first && reads.path.as_os_str() == path.as_os_str();
        if let Some(at) = open.iter().rposition(held) {
            if at + 1 < open.len() {
                let one = open.remove(at);
                open.push(one);
            }
            return open[open.len() - 1].1.clone();
        }
        // A segment that was moved is asked for where it is now.
        open.retain(|(held, _)| *held != first);
        if open.len() >= KEPT {
            open.remove(0);
        }
        let reads = Arc::new(Reads::of(path));
        open.push((first, reads.clone()));
        reads
    }

    /// The files of one segment let go of, before it is moved or what is beside it is written again.
    pub(super) fn forget(&self, first: u64) {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).retain(|(held, _)| *held != first);
    }

    /// Every file let go of, before segments are written again.
    pub(super) fn clear(&self) {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// The segments whose files are kept, each by its first frame, the one asked for last at the end.
    #[cfg(test)]
    pub(super) fn firsts(&self) -> Vec<u64> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner).iter().map(|(first, _)| *first).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::store::{Trouble, index_bytes};
    use super::{Indexed, KEPT, Kept, LONG_FRAME, Place, frame_in, place_among};
    use skelpy_core::log::event::record;
    use skelpy_core::log::frame::{Framed, frame_into};
    use skelpy_core::value::Value;
    use std::fs::File;
    use std::path::Path;
    use std::sync::Arc;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("skelpy-reads-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a folder");
        dir
    }

    fn place_in(path: &Path, seq: u64) -> Result<Place, Trouble> {
        Indexed::open(path)?.place(seq)
    }

    // The index of a segment read at the place of an event says what it says read whole, of every event from before
    // its first to after its last, whichever events were removed from the segment, with the place of the event after
    // it; one that holds nothing says every event is before it, and one that is not an index is said.
    #[test]
    fn an_index_read_at_the_place_of_an_event_says_what_it_says_read_whole() {
        type Keeps = fn(u64) -> bool;
        let dir = scratch("place");
        let path = dir.join("0000000000000100.idx");
        let kept: [(&str, Keeps); 7] = [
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
            let opened = Indexed::open(&path).expect("it opens");
            assert_eq!(opened.first(), index.first().map(|(seq, _)| *seq), "{which}");
            for seq in 95..405 {
                assert_eq!(opened.place(seq).expect("it reads"), place_among(&index, seq), "{which}: event {seq}");
            }
        }
        assert_eq!(place_among(&[(100, 700), (101, 707)], 100), Place::At(700, Some(707)));
        assert_eq!(place_among(&[(100, 700), (101, 707)], 101), Place::At(707, None));
        std::fs::write(&path, []).expect("an index of nothing");
        assert_eq!(Indexed::open(&path).expect("it opens").first(), None);
        assert_eq!(place_in(&path, 100).expect("it reads"), Place::Before);
        std::fs::write(&path, [0u8; 40]).expect("what is not an index");
        assert!(matches!(place_in(&path, 100), Err(Trouble::Damage(_))));
        std::fs::remove_file(&path).expect("a removal");
        assert!(matches!(place_in(&path, 100), Err(Trouble::Io(_))));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A frame is read the same whatever is known of what follows it: nothing, the place of the next event right after
    // it, one further on with frames between, one too far to be read with it, or a place that is wrong, before the
    // frame ends or past the end of the file. A frame longer than what is read with the next is read whole, and a place
    // that holds no frame gives none, whatever length its bytes say.
    #[test]
    fn a_frame_is_read_the_same_whatever_is_known_of_what_follows_it() {
        let dir = scratch("frame");
        let path = dir.join("frames");
        let salt = Some(&b"salt"[..]);
        let long = "long ".repeat(LONG_FRAME / 4);
        let values: Vec<Value> = ["first", long.as_str(), "third", "fourth", "last"]
            .iter()
            .zip(1..)
            .map(|(name, seq)| record(vec![("name", Value::text(*name)), ("seq", Value::Int(seq))]))
            .collect();
        let mut bytes = vec![0u8; 12];
        let mut places = Vec::new();
        for value in &values {
            places.push(bytes.len() as u64);
            frame_into(value, salt, Framed::Log, &mut bytes).expect("a frame");
        }
        let end = bytes.len() as u64;
        std::fs::write(&path, &bytes).expect("a file");
        let file = File::open(&path).expect("it opens");
        for (at, value) in values.iter().enumerate() {
            let after = places.get(at + 1).copied();
            let further = places.get(at + 2).copied();
            let inside = [5, 8, 9, 20].map(|bytes| Some(places[at] + bytes));
            let known = [None, after, further, Some(end), Some(end + 100), Some(places[at]), Some(0)];
            for next in known.into_iter().chain(inside) {
                let read = frame_in(&file, places[at], next, salt).expect("it reads");
                assert_eq!(read.as_ref(), Some(value), "frame {at} with {next:?} after it");
            }
        }
        for next in [None, Some(places[1]), Some(end)] {
            assert_eq!(frame_in(&file, places[0] + 1, next, salt).expect("it reads"), None, "no frame, {next:?}");
            assert_eq!(frame_in(&file, end, next, salt).expect("it reads"), None, "the end, {next:?}");
            assert_eq!(frame_in(&file, end + 50, next, salt).expect("it reads"), None, "past the end, {next:?}");
        }
        assert_eq!(frame_in(&file, places[0], None, Some(&b"other"[..])).expect("it reads"), None, "another salt");
        // A place whose bytes say a length no file holds: nothing is there, and no room is made for it.
        bytes.extend_from_slice(&0x7FFF_FFF0_u32.to_le_bytes());
        bytes.extend_from_slice(&[7; 64]);
        std::fs::write(&path, &bytes).expect("a file");
        let file = File::open(&path).expect("it opens");
        for next in [None, Some(end + 40), Some(end + 68)] {
            assert_eq!(frame_in(&file, end, next, salt).expect("it reads"), None, "a length of nothing, {next:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    // A store keeps the files of the segments asked for last, and no more than it says: one asked for again is the
    // same files, the one asked for longest ago gives its place to a new one, one let go of is opened anew, and one
    // that was moved is asked for where it is.
    #[test]
    fn the_files_of_the_segments_asked_for_last_are_kept_and_no_more() {
        let dir = scratch("kept");
        let kept = Kept::default();
        let path = |first: u64| dir.join(format!("{first}.seg"));
        let one = kept.of(1, &path(1));
        assert!(Arc::ptr_eq(&one, &kept.of(1, &path(1))), "asked for again, the same files");
        for first in 2..=KEPT as u64 {
            let _ = kept.of(first, &path(first));
        }
        assert!(Arc::ptr_eq(&one, &kept.of(1, &path(1))), "as many as are kept, each still there");
        assert_eq!(kept.firsts().len(), KEPT);
        assert_eq!(kept.firsts().last(), Some(&1), "the one asked for last is last");
        let _ = kept.of(100, &path(100));
        assert_eq!(kept.firsts().len(), KEPT, "no more than are kept");
        assert!(!kept.firsts().contains(&2), "the one asked for longest ago gave its place");
        assert!(Arc::ptr_eq(&one, &kept.of(1, &path(1))), "and the one asked for since did not");
        kept.forget(1);
        assert!(!kept.firsts().contains(&1));
        assert!(!Arc::ptr_eq(&one, &kept.of(1, &path(1))), "let go of, it is opened anew");
        let moved = kept.of(1, &dir.join("archive").join("1.seg"));
        assert!(!Arc::ptr_eq(&moved, &kept.of(1, &path(1))), "moved, it is asked for where it is");
        assert_eq!(kept.firsts().iter().filter(|first| **first == 1).count(), 1, "and kept once");
        kept.clear();
        assert!(kept.firsts().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
