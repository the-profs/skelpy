//! The room of a segment, made ahead of its frames (docs/design/disk.md, "A commit that waits for its own bytes").
//! A write that makes a file longer is on the disk once the file system has written, in its journal, where the new
//! bytes are and how long the file is, and that waits for whatever else the journal is writing; bytes written over
//! ones the disk holds wait for themselves alone. So the store of a server makes the next segment before it is
//! needed: a file of zeros as long as a segment, `segments/ahead`, written by a thread of its own. The segment is
//! begun in it, its head written over the first zeros and the file given the segment's name, and its frames are then
//! written over the rest. What follows the last frame of such a segment is the zeros not yet written over, which is
//! how opening the log tells where its frames end (`Store::open`).

use crate::disk::{self, PIECE};
use std::fs::{File, OpenOptions};
use std::io::{self, Read as _};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;

/// Whether room is made ahead: on Linux, where it was measured. Bytes written over zeros are there on the disk when
/// they are written, and nothing else; what macOS and Windows wait for then was not measured, and a store reads and
/// writes a segment with room on each of them all the same.
pub const MADE_AHEAD: bool = cfg!(target_os = "linux");

// The name of the room in `segments/`, and the name it is made under.
const AHEAD: &str = "ahead";
const MAKING: &str = "ahead.tmp";

/// The room of the next segment of a store.
#[derive(Default)]
pub(super) struct Room {
    // Whether the store makes any: a server's, where room is made ahead.
    on: bool,
    state: State,
    // Told to the thread that makes it when the store ends: it stops before its next piece.
    stop: Arc<AtomicBool>,
}

#[derive(Default)]
enum State {
    // There is none, and none is being made.
    #[default]
    None,
    // A thread is making it, and says whether it did.
    Making(JoinHandle<bool>),
    // It is there: zeros, and nothing else after where a head goes.
    Ready,
    // The disk refused it: none is made until the next segment begins.
    Refused,
}

impl Room {
    /// From now on the store makes room ahead, where room is (`MADE_AHEAD`).
    pub(super) fn on(&mut self) {
        self.on = MADE_AHEAD;
    }

    /// Whether room would be made now if it were asked for: none is there, being made, or refused.
    pub(super) fn wanted(&self) -> bool {
        self.on && matches!(self.state, State::None)
    }

    /// Room of this many bytes made in a folder of segments, whose heads take `head` bytes, by a thread; nothing where
    /// none is wanted. Where no thread starts, none is made.
    pub(super) fn make(&mut self, segments: &Path, bytes: u64, head: u64) {
        if !self.wanted() {
            return;
        }
        let (segments, stop) = (segments.to_path_buf(), Arc::clone(&self.stop));
        let make = move || made(&segments, bytes, head, &stop).is_ok();
        let making = std::thread::Builder::new().name("skelpy-ahead".into()).spawn(make);
        self.state = making.map_or(State::Refused, State::Making);
    }

    /// Whether it is there, without waiting for what is making it.
    pub(super) fn ready(&mut self) -> bool {
        if matches!(&self.state, State::Making(making) if making.is_finished()) {
            return self.wait();
        }
        matches!(self.state, State::Ready)
    }

    /// Whether it is there, once what is making it is done.
    pub(super) fn wait(&mut self) -> bool {
        if matches!(self.state, State::Making(_))
            && let State::Making(making) = std::mem::take(&mut self.state)
        {
            self.state = if making.join().unwrap_or(false) { State::Ready } else { State::Refused };
        }
        matches!(self.state, State::Ready)
    }

    /// A segment at a path of the folder that holds these bytes, its head when it is begun, or its head and its frames
    /// when it is written again; and how long its file is. In the room, when it is there: the bytes are written over
    /// the first zeros and made durable, a piece at a time, and the file is then given the segment's name, so under
    /// that name it holds all of them from the first moment. Otherwise they are written whole beside its place and
    /// moved there, and the file is as long as they are. A segment of that name gives way to it.
    pub(super) fn put(&mut self, segments: &Path, path: &Path, bytes: &[u8]) -> io::Result<u64> {
        let ready = self.ready();
        // Room that was refused is asked for again for the next segment; room being made is waited for no longer
        // than this, and serves the segment after.
        if !matches!(self.state, State::Making(_)) {
            self.state = State::None;
        }
        let ahead = segments.join(AHEAD);
        let file = match OpenOptions::new().write(true).open(&ahead) {
            Ok(file) if ready => Some(file),
            Ok(_) => None,
            // Taken away since it was made, by whoever tidied the folder: the segment is begun without it.
            Err(err) if !ready || err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        let Some(mut file) = file else {
            disk::replace_file(path, bytes)?;
            return Ok(bytes.len() as u64);
        };
        // What a stop leaves of this under the room's name is no room, and is taken away by what makes the next.
        let length = file.metadata()?.len();
        for piece in bytes.chunks(PIECE) {
            disk::write(&mut file, piece)?;
            disk::sync(&file)?;
        }
        disk::rename(&ahead, path)?;
        disk::sync_dir(segments)?;
        Ok(length.max(bytes.len() as u64))
    }
}

impl Drop for Room {
    // A store that ends leaves no thread writing in its folder: what is making the room stops before its next piece.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.wait();
    }
}

// The room made: a file of zeros of this many bytes at `ahead`. One that is there, as a server that stopped left it,
// is taken when it is that long and holds zeros after where a head goes: a stop may have left in it the head of the
// segment it was about to be, which the next head is written over. Any other is taken away, as one that a stop left
// with a part of a segment written again in it. It is made under another name, a piece at a time (`PIECE`), each on
// the disk before the next, so the commits of the log beside it wait for no more than a piece, and given its name once
// it is whole: a file of that name is all zeros, whenever the process stopped.
fn made(segments: &Path, bytes: u64, head: u64, stop: &AtomicBool) -> io::Result<()> {
    let making = segments.join(MAKING);
    let whole = made_whole(segments, &making, bytes, head, stop);
    // What a disk that refused left of it holds room the log may need for its frames, and is given back at once. A
    // store that ended leaves what was made, which the next one takes away.
    if whole.is_err() && !stop.load(Ordering::Relaxed) {
        let _ = disk::remove_in_pieces(&making);
    }
    whole
}

fn made_whole(segments: &Path, making: &Path, bytes: u64, head: u64, stop: &AtomicBool) -> io::Result<()> {
    let ahead = segments.join(AHEAD);
    match is_room(&ahead, bytes, head) {
        Ok(true) => return Ok(()),
        Ok(false) => disk::remove_in_pieces(&ahead)?,
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }
    // What a stop left of one being made gives its room back a piece at a time too.
    if making.exists() {
        disk::remove_in_pieces(making)?;
    }
    let mut file = File::create(making)?;
    let zeros = vec![0; PIECE];
    let mut left = bytes;
    while left > 0 {
        if stop.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let piece = usize::try_from(left).map_or(PIECE, |left| left.min(PIECE));
        disk::write(&mut file, &zeros[..piece])?;
        disk::sync(&file)?;
        left -= piece as u64;
    }
    disk::rename(making, &ahead)?;
    disk::sync_dir(segments)
}

// Whether a file is room of this many bytes: that long, and zeros after its first `head` bytes.
fn is_room(path: &Path, bytes: u64, head: u64) -> io::Result<bool> {
    let mut file = File::open(path)?;
    if file.metadata()?.len() != bytes {
        return Ok(false);
    }
    let (zeros, mut piece) = (vec![0; PIECE], vec![0; PIECE]);
    let mut at = 0u64;
    loop {
        let read = file.read(&mut piece)?;
        if read == 0 {
            return Ok(at == bytes);
        }
        let from = usize::try_from(head.saturating_sub(at)).map_or(read, |from| from.min(read));
        if piece[from..read] != zeros[from..read] {
            return Ok(false);
        }
        at += read as u64;
    }
}

/// How many bytes at the end of these are zeros.
pub(super) fn zeros_at_end(bytes: &[u8]) -> usize {
    const AT_ONCE: usize = 4096;
    let zeros = [0u8; AT_ONCE];
    let whole: usize =
        bytes.rchunks(AT_ONCE).take_while(|chunk| **chunk == zeros[..chunk.len()]).map(<[u8]>::len).sum();
    let rest = &bytes[..bytes.len() - whole];
    whole + rest.iter().rev().take_while(|byte| **byte == 0).count()
}

#[cfg(test)]
mod tests {
    use super::{AHEAD, MADE_AHEAD, MAKING, Room, is_room, made, zeros_at_end};
    use crate::disk::{PIECE, Refusal, refuse, steps};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::AtomicBool;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("skelpy-room-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("a folder");
        dir
    }

    // Room the disk refuses a part of gives back what was written of it at once: a disk with less free than a
    // segment is left as free as it was. A store that ended leaves what was made to the next one.
    #[test]
    fn room_the_disk_refuses_gives_back_what_was_written_of_it() {
        let dir = scratch("refused");
        let bytes = 3 * PIECE as u64;
        // The third megabyte is refused: two were written.
        refuse(Some(Refusal::Only(5)));
        let refused = made(&dir, bytes, 12, &AtomicBool::new(false));
        refuse(None);
        assert!(refused.is_err() && !dir.join(MAKING).exists() && !dir.join(AHEAD).exists());
        // A store that ended while its room was made: the file is as the thread left it.
        fs::write(dir.join(MAKING), [0; 64]).expect("a file");
        let ended = AtomicBool::new(true);
        assert!(made(&dir, bytes, 12, &ended).is_err() && dir.join(MAKING).exists());
        made(&dir, bytes, 12, &AtomicBool::new(false)).expect("room");
        assert_eq!(fs::metadata(dir.join(AHEAD)).expect("the room").len(), bytes);
        fs::remove_dir_all(dir).expect("it goes");
    }

    #[test]
    fn the_zeros_at_the_end_are_counted_whatever_comes_before() {
        for (before, zeros) in [(0, 0), (0, 5), (3, 0), (3, 1), (7, 4095), (1, 4096), (5000, 4097), (2, 3 * 4096 + 9)] {
            let bytes = [vec![7u8; before], vec![0u8; zeros]].concat();
            assert_eq!(zeros_at_end(&bytes), zeros, "{before} bytes and {zeros} zeros");
        }
        assert_eq!(zeros_at_end(&[0, 0, 1, 0, 0, 0]), 3);
    }

    // Room made whole is a file of zeros of its length under its name, and nothing under the name it was made by; a
    // stop at any change of the disk leaves no file under its name that is not all of it.
    #[test]
    fn room_is_under_its_name_only_once_it_is_whole() {
        let dir = scratch("made");
        let bytes = 2 * PIECE as u64 + 100;
        let go = AtomicBool::new(false);
        refuse(None);
        made(&dir, bytes, 12, &go).expect("room");
        let whole = steps();
        assert_eq!(fs::read(dir.join(AHEAD)).expect("the room"), vec![0u8; 2 * PIECE + 100]);
        assert!(!dir.join(MAKING).exists());
        // Made again, it is taken as it is: nothing of the disk changes.
        refuse(None);
        made(&dir, bytes, 12, &go).expect("room");
        assert_eq!(steps(), 0);
        for stop in 1..=whole {
            let dir = scratch(&format!("stop-{stop}"));
            refuse(Some(Refusal::From(stop)));
            assert!(made(&dir, bytes, 12, &go).is_err(), "stopped at change {stop}");
            refuse(None);
            // The last change makes its name durable: it is whole by then.
            let held = fs::read(dir.join(AHEAD)).ok();
            assert!(held.is_none() || stop == whole, "stopped at change {stop}");
            // What the stop left is no hindrance to the room made after it.
            made(&dir, bytes, 12, &go).expect("room after the stop");
            assert_eq!(fs::read(dir.join(AHEAD)).expect("the room").len() as u64, bytes, "stopped at change {stop}");
            assert!(is_room(&dir.join(AHEAD), bytes, 12).expect("it reads"), "stopped at change {stop}");
            fs::remove_dir_all(&dir).expect("the folder goes");
        }
        refuse(None);
        fs::remove_dir_all(&dir).expect("the folder goes");
    }

    // Room a server left is taken when it is zeros after where a head goes, and of the length asked: one of another
    // length, or with anything else in it, is made again.
    #[test]
    fn room_that_was_left_is_taken_only_when_it_is_zeros_of_the_length_asked() {
        let dir = scratch("left");
        let go = AtomicBool::new(false);
        let path = dir.join(AHEAD);
        let mut with_head = vec![0u8; 5000];
        with_head[..12].copy_from_slice(b"SKS2\x07\0\0\0\0\0\0\0");
        fs::write(&path, &with_head).expect("a file");
        assert!(is_room(&path, 5000, 12).expect("it reads"));
        made(&dir, 5000, 12, &go).expect("room");
        assert_eq!(fs::read(&path).expect("the room"), with_head, "a head a stop left is left");
        for (at, why) in [(12, "a byte after the head"), (4999, "its last byte"), (4096, "a byte of its second part")] {
            let mut other = with_head.clone();
            other[at] = 1;
            fs::write(&path, &other).expect("a file");
            assert!(!is_room(&path, 5000, 12).expect("it reads"), "{why}");
            made(&dir, 5000, 12, &go).expect("room");
            assert_eq!(fs::read(&path).expect("the room"), vec![0u8; 5000], "{why}");
        }
        made(&dir, 4000, 12, &go).expect("room");
        assert_eq!(fs::read(&path).expect("the room").len(), 4000, "of another length");
        // One told to stop makes nothing.
        fs::remove_file(&path).expect("it goes");
        assert!(made(&dir, 4000, 12, &AtomicBool::new(true)).is_err());
        assert!(!path.exists());
        fs::remove_dir_all(&dir).expect("the folder goes");
    }

    // A segment is begun in the room when it is there, and is then as long as the room; without it, it is its head.
    // The room is made by a thread only for a store that asked, and only where room is made.
    #[test]
    fn a_segment_is_begun_in_the_room_that_is_there() {
        let dir = scratch("begun");
        let head = b"SKS2\x09\0\0\0\0\0\0\0";
        let mut room = Room::default();
        room.make(&dir, 4096, 12);
        assert!(!room.wait() && !dir.join(AHEAD).exists(), "a store that did not ask makes none");
        assert_eq!(room.put(&dir, &dir.join("one.seg"), head).expect("begun"), 12);
        assert_eq!(fs::read(dir.join("one.seg")).expect("the segment"), head);
        room.on();
        room.make(&dir, 4096, 12);
        assert_eq!(room.wait(), MADE_AHEAD);
        if !MADE_AHEAD {
            return;
        }
        // A segment of the name, with no frame in it, gives way to the one begun in the room.
        refuse(None);
        assert_eq!(room.put(&dir, &dir.join("one.seg"), head).expect("begun"), 4096);
        assert_eq!(steps(), 4, "the head, on the disk, the name, and the folder");
        let begun = fs::read(dir.join("one.seg")).expect("the segment");
        assert_eq!((&begun[..12], &begun[12..]), (&head[..], &[0u8; 4084][..]));
        assert!(!dir.join(AHEAD).exists() && !room.ready());
        // The room is asked for again after it was used, and one taken away is not missed.
        room.make(&dir, 4096, 12);
        assert!(room.wait());
        fs::remove_file(dir.join(AHEAD)).expect("it goes");
        assert_eq!(room.put(&dir, &dir.join("two.seg"), head).expect("begun"), 12);
        // A stop at any change of beginning in the room leaves no segment that is not begun whole, and the room made
        // after it is zeros again but for the head the stop may have left.
        for stop in 1..=4 {
            room.make(&dir, 4096, 12);
            assert!(room.wait());
            let path = dir.join(format!("stopped-{stop}.seg"));
            refuse(Some(Refusal::From(stop)));
            assert!(room.put(&dir, &path, head).is_err(), "stopped at change {stop}");
            refuse(None);
            if let Ok(begun) = fs::read(&path) {
                assert_eq!((&begun[..12], begun.len(), stop), (&head[..], 4096, 4), "stopped at change {stop}");
            }
        }
        // A segment written again in the room holds its frames whole under its name, and the zeros after them; what
        // a stop left of it in the room is no room, and the room is made again.
        let again = [head.as_slice(), &[7u8; 3000]].concat();
        for stop in 1..=5 {
            room.make(&dir, 4096, 12);
            assert!(room.wait());
            let path = dir.join(format!("again-{stop}.seg"));
            refuse(Some(Refusal::From(stop)));
            assert_eq!(room.put(&dir, &path, &again).is_err(), stop < 5, "stopped at change {stop}");
            refuse(None);
            if let Ok(written) = fs::read(&path) {
                let whole = written[..3012] == again[..] && written[3012..] == [0u8; 1084];
                assert!(stop >= 4 && whole, "stopped at {stop}");
            }
        }
        room.make(&dir, 4096, 12);
        assert!(room.wait() && is_room(&dir.join(AHEAD), 4096, 12).expect("it reads"));
        fs::remove_dir_all(&dir).expect("the folder goes");
    }
}
