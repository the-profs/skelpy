//! The room of a segment made ahead of its frames, and the writes of a segment that say where they begin
//! (docs/design/disk.md, "A commit that waits for its own bytes"): frames written over zeros read back, the log opens
//! with its room and goes on in it, room a segment did not use is cut away before the next begins, a stop at any change
//! of beginning a segment in its room leaves a log that opens, the last segment written again has room after, a copy
//! and what a log keeps of itself hold the frames and not the room, a frame written again says of its write what it
//! said, and the last segment of a build before is read by its own rule and never appended to.
//!
//! Room is made ahead on Linux alone (`MADE_AHEAD`), and the tests of the room a store makes say nothing elsewhere:
//! they return at once. What a store does with a segment that has room is the same on every system, and is tested on
//! each with room written by hand, zeros after the frames of the last segment (`with_zeros`).

use skelpy_core::log::frame::{Framed, begins_write, frame_into, frame_length, salt_of};
use skelpy_core::value::{Rec, Value};
use skelpy_runtime::disk::{Refusal, refuse, steps};
use skelpy_runtime::log::before::{before_of, keep};
use skelpy_runtime::log::room::MADE_AHEAD;
use skelpy_runtime::log::store::{Cut, Reading, Store, Trouble};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

// A folder of its own for each test, made empty.
fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "skelpy-room-of-{}-{name}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("a folder");
    dir
}

fn rec(fields: Vec<(&str, Value)>) -> Value {
    Value::Rec(Rec::sorted(fields.into_iter().map(|(name, value)| (name.into(), value)).collect()))
}

fn root() -> Value {
    rec(vec![
        ("k", Value::text("skelpy-log")),
        ("salt", Value::text("00112233445566778899aabbccddeeff")),
        ("format", Value::Int(4)),
        ("seq", Value::Int(0)),
    ])
}

// The event of a number: a stone laid on a board, at a place told by its number.
fn event(seq: i64) -> Value {
    rec(vec![
        ("seq", Value::Int(seq)),
        ("name", Value::text("lay")),
        ("args", Value::List(vec![Value::Int(seq % 19), Value::Int(seq / 19), Value::text("black")].into())),
    ])
}

fn events(from: i64, to: i64) -> Vec<Value> {
    (from..=to).map(event).collect()
}

// The segments of a store, in the order of their first frames, each its path and what it holds.
fn segments(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir.join("segments"))
        .expect("the segments")
        .map(|entry| entry.expect("an entry").path())
        .filter(|path| path.extension().is_some_and(|ending| ending == "seg"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| {
            let held = fs::read(&path).expect("a segment");
            (path, held)
        })
        .collect()
}

// The names of what a folder of segments holds besides its segments and what is beside each.
fn others(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir.join("segments"))
        .expect("the segments")
        .map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned())
        .filter(|name| !["seg", "idx", "find"].iter().any(|ending| name.ends_with(ending)))
        .collect();
    names.sort();
    names
}

// Events appended as one write, on the disk when this returns.
fn commit(store: &mut Store, values: &[Value]) {
    store.append(values).expect("an append");
    store.sync().expect("a sync");
}

// A store of segments of 4096 bytes that keeps room made ahead, with one write in it, of three events, and the room of
// its next segment made: the first segment has none, so the next write begins a segment in the room.
fn with_room(name: &str) -> (PathBuf, Store) {
    let dir = scratch(name).join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(4096);
    store.make_room_ahead();
    assert!(!store.room_made(), "a log that holds nothing has no room made");
    commit(&mut store, &events(1, 3));
    assert!(store.room_made(), "room is made once the log holds a sixty-fourth of a segment");
    assert_eq!(fs::read(dir.join("segments").join("ahead")).expect("the room"), vec![0u8; 4096]);
    (dir, store)
}

fn frames_of(dir: &Path, reading: Reading) -> (Vec<Value>, Option<Cut>) {
    let (_, opened) = Store::open(dir, reading).expect("it opens");
    (opened.frames, opened.cut)
}

// A store whose last segment has room after its frames, written by hand as a segment begun in room has it, on any
// system: three events in one write, and so many zeros after them.
fn with_zeros(name: &str, room: usize) -> (PathBuf, Store) {
    let dir = scratch(name).join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    commit(&mut store, &events(1, 3));
    drop(store);
    let (path, frames) = segments(&dir).remove(0);
    fs::write(&path, [frames.as_slice(), &vec![0; room]].concat()).expect("a write");
    let (store, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!((opened.frames, opened.cut, store.written()), (events(1, 3), None, frames.len() as u64));
    (dir, store)
}

// The folder of a test that ended well, taken away: one that did not is left to be looked at.
fn done(dir: &Path) {
    fs::remove_dir_all(dir.parent().expect("the folder of the test")).expect("it goes");
}

// An event written again by a forget: its name changed.
fn lifted(value: Value) -> Value {
    match value.field("seq") {
        Some(Value::Int(seq)) => rec(vec![("seq", Value::Int(*seq)), ("name", Value::text("lifted"))]),
        _ => value,
    }
}

// What a store does with a segment that has room, on any system. Room it did not use is cut away before the next
// segment begins; a write the disk refuses is cut away with the room, and the store goes on where its frames end; the
// last segment written again with no room made ends where its frames do; and a copy, and what a log keeps of itself,
// hold the frames and not the room, nor a file still under the name it is made by.
#[test]
fn a_segment_with_room_is_cut_copied_and_written_again_as_its_frames_on_any_system() {
    let (dir, mut store) = with_zeros("zeros-unused", 4096);
    store.set_segment_bytes(700);
    let mut next = 4;
    while segments(&dir).len() == 1 {
        commit(&mut store, &events(next, next + 2));
        next += 3;
    }
    let left = segments(&dir).remove(0).1;
    assert!((700..1000).contains(&left.len()) && left[left.len() - 8..] != [0; 8], "{} bytes", left.len());
    drop(store);
    assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, next - 1), None));
    done(&dir);

    let (dir, mut store) = with_zeros("zeros-refused", 4096);
    let frames = store.written();
    refuse(Some(Refusal::Only(1)));
    assert!(store.append(&events(4, 6)).is_err(), "the write is refused");
    refuse(None);
    assert!(!store.in_doubt());
    assert_eq!((segments(&dir)[0].1.len() as u64, store.written()), (frames, frames), "cut away, and the room");
    commit(&mut store, &events(4, 6));
    assert_eq!(segments(&dir)[0].1.len() as u64, store.written());
    drop(store);
    assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, 6), None));
    done(&dir);

    let (dir, mut store) = with_zeros("zeros-again", 4096);
    store.rewrite(&[2], &mut lifted).expect("written again");
    assert_eq!(segments(&dir)[0].1.len() as u64, store.written());
    commit(&mut store, &events(4, 4));
    drop(store);
    let (frames, cut) = frames_of(&dir, Reading::FromCheckpoint);
    assert_eq!((frames.len(), frames[1].field("name"), cut), (4, Some(&Value::text("lifted")), None));
    done(&dir);

    let (dir, store) = with_zeros("zeros-copied", 4096);
    let written = usize::try_from(store.written()).expect("a length");
    fs::write(dir.join("segments").join("0000000000000001.idx.tmp"), [1; 40]).expect("a file");
    fs::write(dir.join("checkpoints").join("0000000000000003.ckp.tmp"), [1; 40]).expect("a file");
    let copy = dir.with_file_name("copy.sky.log");
    store.copy_to(&copy).expect("a copy");
    keep(&dir, store.written()).expect("the log kept");
    drop(store);
    for kept in [copy, before_of(&dir)] {
        let held = segments(&kept);
        assert_eq!((held.len(), held[0].1.len()), (1, written), "{}", kept.display());
        assert_eq!(frames_of(&kept, Reading::Look), (events(1, 3), None), "{}", kept.display());
        for part in ["segments", "checkpoints"] {
            let names: Vec<_> = fs::read_dir(kept.join(part)).map(|held| held.flatten().collect()).unwrap_or_default();
            assert!(names.iter().all(|entry| !entry.file_name().to_string_lossy().ends_with(".tmp")), "{names:?}");
        }
    }
    done(&dir);
}

// A segment the disk refused to write again is as it was, or written again whole, and the store that goes on reads
// every event of it either way: what it holds of the segment is what the disk holds.
#[test]
fn a_segment_the_disk_refused_to_write_again_is_read_by_the_store_that_goes_on() {
    for only in 1..60 {
        let dir = scratch(&format!("again-refused-{only}")).join("app.sky.log");
        let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(400);
        let mut next = 1;
        while segments(&dir).len() < 2 {
            commit(&mut store, &events(next, next + 2));
            next += 3;
        }
        // Every event of the full segment is made shorter: the segment loses more than a frame, so a store that took
        // it for written again when it was not would not read to its end.
        let (path, before) = segments(&dir).remove(0);
        let full = i64::try_from(places(&before).len()).expect("a count");
        let all: Vec<u64> = (1..=full).map(|seq| u64::try_from(seq).expect("a number")).collect();
        refuse(Some(Refusal::Only(only)));
        let written = store.rewrite(&all, &mut lifted).is_ok();
        let made = steps();
        refuse(None);
        let after = fs::read(&path).expect("the segment");
        let last_frame = before.len() - places(&before).last().expect("a frame");
        assert!(after == before || after.len() + last_frame < before.len(), "change {only} refused");
        for seq in 1..next {
            let read = store.event(u64::try_from(seq).expect("a number")).expect("a read");
            let as_it_was = read == Some(event(seq));
            assert!(
                as_it_was || (seq <= full && read == Some(lifted(event(seq)))),
                "change {only} refused: event {seq}"
            );
            assert!(seq > full || !written || !as_it_was, "change {only} refused: event {seq} is written again");
        }
        let mut frames = 0;
        let mut count = |_| {
            frames += 1;
            Ok(())
        };
        store.each_frame(&mut count).expect("every frame reads");
        assert_eq!(frames, next - 1, "change {only} refused");
        drop(store);
        done(&dir);
        if made < only {
            assert!(written && only > 4, "{only} changes");
            return;
        }
    }
    panic!("writing a full segment again makes fewer changes than that");
}

// A segment that is not the last is as long as its frames: zeros after them are damage, whatever follows.
#[test]
fn zeros_after_the_frames_of_a_segment_that_is_not_the_last_are_damage() {
    let dir = scratch("zeros-full").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(400);
    let mut next = 1;
    while segments(&dir).len() < 2 {
        commit(&mut store, &events(next, next + 2));
        next += 3;
    }
    drop(store);
    assert_eq!(frames_of(&dir, Reading::Whole), (events(1, next - 1), None));
    let (path, frames) = segments(&dir).remove(0);
    fs::write(&path, [frames.as_slice(), &[0; 64]].concat()).expect("a write");
    for reading in [Reading::Whole, Reading::Look] {
        assert!(matches!(Store::open(&dir, reading), Err(Trouble::Damage(_))), "{reading:?}");
    }
    done(&dir);
}

#[test]
fn frames_are_written_over_the_room_made_ahead_and_read_back() {
    if !MADE_AHEAD {
        return;
    }
    let (dir, mut store) = with_room("over");
    let short = store.written();
    assert_eq!((segments(&dir).len(), others(&dir)), (1, vec!["ahead".to_string()]));
    // The first segment gives way to the next though it is far from full: its frames made its file longer.
    commit(&mut store, &events(4, 6));
    let held = segments(&dir);
    assert_eq!((held.len(), held[0].1.len() as u64, held[1].1.len()), (2, short, 4096));
    assert!(held[1].1.starts_with(b"SKS2") && held[1].0.ends_with("0000000000000004.seg"));
    let written = usize::try_from(store.written()).expect("a length");
    assert!((13..2048).contains(&written), "{written} bytes of frames");
    assert!(held[1].1[written..].iter().all(|byte| *byte == 0), "what follows the frames is room");
    // The room of the next is made as soon as this one's was taken, and the next segment begins in it when this one
    // is full: a full segment is as long as its frames.
    assert!(store.room_made() && others(&dir) == ["ahead"]);
    let mut next = 7;
    while segments(&dir).len() == 2 {
        commit(&mut store, &events(next, next + 2));
        next += 3;
    }
    let held = segments(&dir);
    assert_eq!((held.len(), held[2].1.len()), (3, 4096));
    assert!(held[1].1.len() >= 4096 && held[1].1[held[1].1.len() - 8..] != [0; 8], "no room is left in a full segment");
    let all = events(1, next - 1);
    drop(store);
    // The log opens with its room, which is not cut away, and goes on in it.
    assert_eq!(frames_of(&dir, Reading::Look), (all.clone(), None));
    let (mut store, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!((opened.frames, opened.cut), (all, None));
    let before = store.written();
    commit(&mut store, &events(next, next));
    assert!(store.written() > before && store.written() < 4096);
    drop(store);
    assert_eq!(segments(&dir)[2].1.len(), 4096);
    assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, next), None));
}

#[test]
fn room_a_segment_did_not_use_is_cut_away_before_the_next_begins() {
    if !MADE_AHEAD {
        return;
    }
    // By the store that began the segment in its room, and by one that opened the log with the room in it.
    for opened_again in [false, true] {
        let (dir, mut store) = with_room(if opened_again { "unused-opened" } else { "unused" });
        commit(&mut store, &events(4, 6));
        assert_eq!(segments(&dir)[1].1.len(), 4096);
        if opened_again {
            drop(store);
            store = Store::open(&dir, Reading::FromCheckpoint).expect("it opens").0;
        }
        // Segments are shorter from now on: this one is full with most of its room left.
        store.set_segment_bytes(700);
        let mut next = 7;
        while segments(&dir).len() == 2 {
            commit(&mut store, &events(next, next + 2));
            next += 3;
        }
        let held = segments(&dir);
        let left = &held[1].1;
        assert!((700..1000).contains(&left.len()), "{} bytes, opened again: {opened_again}", left.len());
        assert!(left[left.len() - 8..] != [0; 8]);
        drop(store);
        assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, next - 1), None));
    }
}

// A file under the name of the room is room to the store that made it, or that looked at what it holds: a store that
// makes none begins its segments beside their place, whatever is under that name.
#[test]
fn a_store_that_makes_no_room_takes_none_that_is_under_its_name() {
    let dir = scratch("left").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(400);
    let ahead = dir.join("segments").join("ahead");
    fs::write(&ahead, [0xAB; 4096]).expect("a file");
    let mut next = 1;
    while segments(&dir).len() < 3 {
        commit(&mut store, &events(next, next + 2));
        next += 3;
    }
    assert_eq!(fs::read(&ahead).expect("it is there"), [0xAB; 4096]);
    assert!(segments(&dir).iter().all(|(_, held)| held.len() < 4096));
    drop(store);
    assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, next - 1), None));
}

// A last segment with no room gives way to the next once that has room, but not while it holds less than a
// sixty-fourth of a segment: the segments shorter than the others are few, and none of them is a handful of frames.
#[test]
fn a_segment_with_no_room_is_not_left_shorter_than_a_sixty_fourth() {
    if !MADE_AHEAD {
        return;
    }
    let dir = scratch("short").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(64 * 400);
    store.make_room_ahead();
    let mut next = 1;
    while !store.room_made() {
        commit(&mut store, &events(next, next + 2));
        next += 3;
    }
    assert!((400..800).contains(&store.written()), "{} bytes", store.written());
    // The room is taken away, as by whoever tidied the folder: the next segment is begun without it.
    fs::remove_file(dir.join("segments").join("ahead")).expect("the room goes");
    commit(&mut store, &events(next, next + 2));
    assert!(store.room_made() && segments(&dir).len() == 2 && store.written() < 400);
    // It has no room, and the next has: it is not left until it holds its sixty-fourth.
    let mut writes = 0;
    while segments(&dir).len() == 2 {
        next += 3;
        commit(&mut store, &events(next, next + 2));
        writes += 1;
    }
    let held = segments(&dir);
    assert!(writes >= 2 && (400..800).contains(&held[1].1.len()), "{writes} writes, {} bytes", held[1].1.len());
    assert_eq!(held[2].1.len(), 64 * 400);
    drop(store);
    assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, next + 2), None));
}

// Each change of the disk that beginning a segment in its room makes, refused with every one after it as when the
// process stops there: the log opens with every write that was answered, and goes on.
#[test]
fn a_stop_at_any_change_of_beginning_a_segment_in_its_room_leaves_a_log_that_opens() {
    if !MADE_AHEAD {
        return;
    }
    let mut whole = None;
    for stop in 1..60 {
        let (dir, mut store) = with_room(&format!("stop-{stop}"));
        refuse(Some(Refusal::From(stop)));
        let written = store.append(&events(4, 6)).and_then(|_| store.sync()).is_ok();
        let made = steps();
        refuse(None);
        drop(store);
        let (mut store, opened) =
            Store::open(&dir, Reading::FromCheckpoint).unwrap_or_else(|err| panic!("stopped at change {stop}: {err}"));
        let read = opened.frames.len();
        assert!(read >= 3 && events(1, 6).starts_with(&opened.frames), "stopped at change {stop}: {read} frames");
        assert!(!written || read == 6, "stopped at change {stop}: a write that was answered is there");
        // It goes on, in room it makes again or finds as the stop left it.
        store.set_segment_bytes(4096);
        store.make_room_ahead();
        let mut next = i64::try_from(read).expect("a count") + 1;
        for _ in 0..3 {
            commit(&mut store, &events(next, next + 2));
            next += 3;
            store.room_made();
        }
        drop(store);
        assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, next - 1), None), "stopped at change {stop}");
        assert!(segments(&dir).last().expect("a segment").1.len() == 4096, "stopped at change {stop}: no room");
        if written {
            whole = Some(made);
            break;
        }
    }
    // The write that begins a segment in its room makes the changes of the segment before it and of what is beside
    // it, the four of the room, and its own two.
    assert!(whole.is_some_and(|whole| whole >= 7), "{whole:?}");
}

// Each change of the disk that beginning a segment in its room makes, refused alone, as by a disk that is full for a
// moment. The store goes on, or says that it is to be opened again, when the segment may be under its name and the
// store does not hold it; and the log opened after holds every write that was answered and no other, in segments that
// follow one another.
#[test]
fn a_change_refused_as_a_segment_is_begun_in_its_room_leaves_a_log_that_goes_on() {
    if !MADE_AHEAD {
        return;
    }
    let (mut refused, mut to_open_again) = (0, 0);
    for only in 1..40 {
        let (dir, mut store) = with_room(&format!("only-{only}"));
        refuse(Some(Refusal::Only(only)));
        let mut answered = if store.append(&events(4, 6)).and_then(|_| store.sync()).is_ok() { 6 } else { 3 };
        let made = steps();
        refuse(None);
        if made < only {
            // The store ends before its folder goes: what makes the room of its next segment may still be writing.
            drop(store);
            done(&dir);
            break;
        }
        refused += 1;
        to_open_again += usize::from(store.in_doubt());
        for _ in 0..4 {
            if store.in_doubt() {
                break;
            }
            store.room_made();
            let next = answered + 1;
            commit(&mut store, &events(next, next + 2));
            answered = next + 2;
        }
        drop(store);
        let opened = Store::open(&dir, Reading::FromCheckpoint).map(|(_, opened)| opened.frames);
        let frames = opened.unwrap_or_else(|err| panic!("change {only} refused: {err}"));
        assert_eq!(frames, events(1, answered), "change {only} refused");
        done(&dir);
    }
    // The changes of the segment before it and of what is beside it, the four of the room, and its own two; and
    // those of the room after the file has its name leave a store that is opened again.
    assert!(refused >= 7 && to_open_again >= 1, "{refused} changes refused, {to_open_again} to open again");
}

// A last segment that holds no frame, as a stop left one that was just begun, gives its name to the segment begun in
// the room: the file of the room takes its place, and the frames are written over its zeros.
#[test]
fn a_segment_with_no_frame_gives_its_name_to_the_one_begun_in_the_room() {
    if !MADE_AHEAD {
        return;
    }
    let (dir, store) = with_room("empty-last");
    drop(store);
    let empty = dir.join("segments").join("0000000000000004.seg");
    fs::write(&empty, [b"SKS2".as_slice(), &4u64.to_le_bytes()].concat()).expect("a segment begun");
    let (mut store, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!((opened.frames, opened.cut, segments(&dir).len()), (events(1, 3), None, 2));
    store.set_segment_bytes(4096);
    store.make_room_ahead();
    assert!(store.room_made());
    commit(&mut store, &events(4, 6));
    let held = segments(&dir);
    let written = usize::try_from(store.written()).expect("a length");
    assert_eq!((held.len(), held[1].0.clone(), held[1].1.len()), (2, empty, 4096));
    assert!(written > 12 && held[1].1[written..].iter().all(|byte| *byte == 0));
    drop(store);
    assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, 6), None));
    done(&dir);
}

// A forget writes the last segment again when it holds an event of the person. It is written in the room of the
// next, so the frames after it are written over zeros as those before were; with no room there, it is as long as its
// frames, and gives way to the next once that has room.
#[test]
fn the_last_segment_written_again_has_room_after() {
    if !MADE_AHEAD {
        return;
    }
    let (dir, mut store) = with_room("again");
    commit(&mut store, &events(4, 9));
    assert!(store.room_made());
    let before = store.written();
    let mut lifted = |value: Value| match value.field("seq") {
        Some(Value::Int(seq)) => rec(vec![("seq", Value::Int(*seq)), ("name", Value::text("lifted"))]),
        _ => value,
    };
    store.rewrite(&[5, 6], &mut lifted).expect("written again");
    let written = usize::try_from(store.written()).expect("a length");
    let held = segments(&dir);
    assert!(store.written() < before && held[1].1.len() == 4096 && held[1].1[written..] == vec![0u8; 4096 - written]);
    // The room it took is made again, and with none there the segment written again is as long as its frames.
    assert!(store.room_made() && others(&dir) == ["ahead"]);
    fs::remove_file(dir.join("segments").join("ahead")).expect("the room goes");
    store.rewrite(&[7], &mut lifted).expect("written again");
    assert_eq!(segments(&dir)[1].1.len() as u64, store.written());
    assert!(store.room_made());
    // The write after it begins a segment in the room made since.
    commit(&mut store, &events(10, 12));
    drop(store);
    let held = segments(&dir);
    assert_eq!((held.len(), held[2].1.len()), (3, 4096));
    let (frames, cut) = frames_of(&dir, Reading::FromCheckpoint);
    let names: Vec<_> = frames.iter().map(|frame| frame.field("name").cloned()).collect();
    let lifted: Vec<_> =
        (1..=12).map(|seq| Some(Value::text(if (5..=7).contains(&seq) { "lifted" } else { "lay" }))).collect();
    assert_eq!((names, cut), (lifted, None));
}

#[test]
fn a_copy_and_what_a_log_keeps_of_itself_hold_the_frames_and_not_the_room() {
    if !MADE_AHEAD {
        return;
    }
    let (dir, mut store) = with_room("copied");
    let mut next = 4;
    while !(segments(&dir).len() == 2 && store.room_made()) {
        commit(&mut store, &events(next, next + 2));
        next += 3;
    }
    let all = events(1, next - 1);
    let written = usize::try_from(store.written()).expect("a length");
    assert_eq!((segments(&dir)[1].1.len(), others(&dir)), (4096, vec!["ahead".to_string()]));
    let copy = dir.with_file_name("copy.sky.log");
    store.copy_to(&copy).expect("a copy");
    keep(&dir, store.written()).expect("the log kept");
    drop(store);
    for kept in [copy, before_of(&dir)] {
        let held = segments(&kept);
        assert_eq!((held.len(), held[1].1.len(), others(&kept)), (2, written, Vec::new()), "{}", kept.display());
        assert_eq!(frames_of(&kept, Reading::Look), (all.clone(), None), "{}", kept.display());
    }
}

// Zeros after the last frame are room, however few are left of them: the log opens with them, cuts nothing, and
// writes over them. What a crash left of a write ends where the zeros of the room after it begin, eight or more, and
// fewer are of what it left.
#[test]
fn zeros_after_the_last_frame_are_room_however_few() {
    for room in [5, 4096] {
        let dir = scratch(&format!("zeros-{room}")).join("app.sky.log");
        let mut store = Store::create(&dir, &root()).expect("a store");
        commit(&mut store, &events(1, 3));
        drop(store);
        let (path, frames) = segments(&dir).remove(0);
        fs::write(&path, [frames.as_slice(), &vec![0; room]].concat()).expect("a write");
        assert_eq!(frames_of(&dir, Reading::Look), (events(1, 3), None), "{room}");
        let (mut store, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
        assert_eq!((opened.frames, opened.cut), (events(1, 3), None), "{room}");
        assert_eq!(fs::read(&path).expect("the segment").len(), frames.len() + room, "nothing is cut");
        commit(&mut store, &events(4, 4));
        drop(store);
        let held = fs::read(&path).expect("the segment");
        assert_eq!(&held[..frames.len()], frames.as_slice());
        assert!(begins_write(&held, frames.len()), "the write follows the frames that were there");
        assert!(held.len() >= frames.len() + room);
        assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, 4), None), "{room}");
        // A write a crash cut, whose bytes end in zeros, and zeros after it: what is cut is said without them.
        let written = frames.len() + 8 + frame_length(&held, frames.len()).expect("a frame");
        let cut = [&held[..written], [9, 9, 9, 0, 0, 0].as_slice(), &vec![0; room]].concat();
        fs::write(&path, &cut).expect("a write");
        assert_eq!(frames_of(&dir, Reading::Look), (events(1, 4), Some(Cut { bytes: 3, frames: 1 })), "{room}");
        assert_eq!(frames_of(&dir, Reading::FromCheckpoint).1, Some(Cut { bytes: 3, frames: 1 }), "{room}");
        assert_eq!(fs::read(&path).expect("the segment").len(), written, "the write is cut away, and the room");
        fs::write(&path, [&held[..written], [9, 9, 9, 0, 0].as_slice()].concat()).expect("a write");
        assert_eq!(frames_of(&dir, Reading::Look), (events(1, 4), Some(Cut { bytes: 5, frames: 1 })), "{room}");
    }
}

// Where the frames of a segment begin, each by the length the one before it says.
fn places(segment: &[u8]) -> Vec<usize> {
    let (mut at, mut out) = (12, Vec::new());
    while let Some(length) = frame_length(segment, at).filter(|length| at + 8 + length <= segment.len()) {
        out.push(at);
        at += 8 + length;
    }
    out
}

// The first frame of each write says so, and no other: a write that follows one not yet on the disk puts it there
// first. A frame written again says of its write what it said, so what tells damage from a write a crash cut is
// what it was.
#[test]
fn a_frame_says_whether_it_begins_a_write_and_says_so_when_it_is_written_again() {
    let dir = scratch("said").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    refuse(None);
    store.append(&events(1, 3)).expect("an append");
    assert_eq!(steps(), 1, "the write");
    store.append(&events(4, 5)).expect("an append");
    assert_eq!(steps(), 3, "the write before made durable, and then the write");
    commit(&mut store, &events(6, 6));
    let first = |dir: &Path| -> Vec<bool> {
        let (_, held) = segments(dir).remove(0);
        places(&held).into_iter().map(|at| begins_write(&held, at)).collect()
    };
    assert_eq!(first(&dir), [true, false, false, true, false, true]);
    let mut changed = |value: Value| match value.field("seq") {
        Some(Value::Int(seq)) => rec(vec![("seq", Value::Int(*seq)), ("name", Value::text("lifted"))]),
        _ => value,
    };
    store.rewrite(&[1, 2, 4], &mut changed).expect("written again");
    drop(store);
    assert_eq!(first(&dir), [true, false, false, true, false, true]);
    let (frames, _) = frames_of(&dir, Reading::FromCheckpoint);
    assert_eq!(frames.iter().filter(|frame| frame.field("name") == Some(&Value::text("lifted"))).count(), 3);
    // A frame of the second write that does not read has the third write after it, and is damage.
    let (path, mut held) = segments(&dir).remove(0);
    let at = places(&held)[4];
    held[at + 6] ^= 1;
    fs::write(&path, &held).expect("a write");
    assert!(matches!(Store::open(&dir, Reading::FromCheckpoint), Err(Trouble::Damage(_))));
    assert_eq!(fs::read(&path).expect("the segment"), held, "nothing of it is cut away");
}

// A segment as a build before wrote it: its head says so, and no frame of it says where a write begins.
fn segment_before(first: u64, values: &[Value]) -> Vec<u8> {
    let salt = salt_of(&root());
    let mut bytes = [b"SKS1".as_slice(), &first.to_le_bytes()].concat();
    for value in values {
        frame_into(value, salt.as_deref(), Framed::Log, &mut bytes).expect("a frame");
    }
    bytes
}

#[test]
fn the_last_segment_of_a_build_before_is_read_by_its_rule_and_never_appended_to() {
    let dir = scratch("before").join("app.sky.log");
    drop(Store::create(&dir, &root()).expect("a store"));
    let (path, _) = segments(&dir).remove(0);
    let before = segment_before(1, &events(1, 5));
    // What does not read at its end is what a crash cut, zeros too, which were never its room; and a frame that
    // does not read with any frame whole after it is damage.
    fs::write(&path, [before.as_slice(), &[0; 16]].concat()).expect("a write");
    assert_eq!(frames_of(&dir, Reading::Look), (events(1, 5), Some(Cut { bytes: 16, frames: 2 })));
    fs::write(&path, &before[..before.len() - 5]).expect("a write");
    assert_eq!(frames_of(&dir, Reading::Look).0, events(1, 4));
    let mut damaged = before.clone();
    damaged[30] ^= 0xFF;
    fs::write(&path, &damaged).expect("a write");
    assert!(matches!(Store::open(&dir, Reading::Look), Err(Trouble::Damage(_))));
    // The next frame begins a segment whose writes say where they begin, and the one before is as it was.
    fs::write(&path, &before).expect("a write");
    let (mut store, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!((opened.frames, opened.cut), (events(1, 5), None));
    commit(&mut store, &events(6, 6));
    commit(&mut store, &events(7, 7));
    drop(store);
    let held = segments(&dir);
    assert_eq!((held.len(), &held[0].1), (2, &before));
    assert!(held[1].1.starts_with(b"SKS2") && held[1].0.ends_with("0000000000000006.seg"));
    assert_eq!(places(&held[1].1).len(), 2);
    assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, 7), None));
    // A log that holds so little is not worth room, though it has two segments now.
    let (mut store, _) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    store.make_room_ahead();
    commit(&mut store, &events(8, 8));
    assert!(!store.room_made() && !dir.join("segments").join("ahead").exists());
    drop(store);
    // Written again while it is the last, it is as long as its frames whatever room there is: zeros after the
    // frames of a segment of a build before are what a crash left, by the rule it is read with.
    let dir = scratch("before-again").join("app.sky.log");
    drop(Store::create(&dir, &root()).expect("a store"));
    let (path, _) = segments(&dir).remove(0);
    fs::write(&path, &before).expect("a write");
    let (mut store, _) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    store.set_segment_bytes(4096);
    store.make_room_ahead();
    assert_eq!(store.room_made(), MADE_AHEAD);
    store.rewrite(&[2], &mut lifted).expect("written again");
    let held = fs::read(&path).expect("the segment");
    assert!(held.starts_with(b"SKS1") && held.len() as u64 == store.written(), "{} bytes", held.len());
    drop(store);
    let (frames, cut) = frames_of(&dir, Reading::FromCheckpoint);
    assert_eq!((frames.len(), frames[1].field("name"), cut), (5, Some(&Value::text("lifted")), None));
    // One with no frame in it gives its name to the segment begun.
    let dir = scratch("before-empty").join("app.sky.log");
    drop(Store::create(&dir, &root()).expect("a store"));
    let (path, _) = segments(&dir).remove(0);
    fs::write(&path, segment_before(1, &[])).expect("a write");
    let (mut store, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert!(opened.frames.is_empty());
    commit(&mut store, &events(1, 2));
    assert!(store.full_segments().is_empty(), "the store holds one segment, and it is the last");
    drop(store);
    let held = segments(&dir);
    assert!(held.len() == 1 && held[0].1.starts_with(b"SKS2"), "{} segments", held.len());
    assert_eq!(frames_of(&dir, Reading::FromCheckpoint), (events(1, 2), None));
}
