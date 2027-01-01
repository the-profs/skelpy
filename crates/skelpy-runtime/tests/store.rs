//! The store of the log: what it writes reads back, a crash at any byte of a commit loses that commit and nothing
//! else, damage is said and not read past, checkpoints are kept two at a time and passed over when they do not read, a
//! forget writes again only what it changes, a copy opens as the store, the keys are deleted where they are, and every
//! log the first build wrote is taken over with its frames, its checkpoints, and its keys, and written again in today's
//! format when it is of an earlier one.

use skelpy_core::hash::{Sha256, sha256_hex};
use skelpy_core::log::frame::{frame, frame_kind, framed, legacy_frames, scan_frames};
use skelpy_core::value::codec::encode;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{Rec, Value};
use skelpy_runtime::disk::{Refusal, refuse};
use skelpy_runtime::log::keyfile::{KeyFile, SLOT};
use skelpy_runtime::log::keys::{Keys, open_value};
use skelpy_runtime::log::old::read_old;
use skelpy_runtime::log::store::{Checkpoint, Reading, Store, Trouble};
use skelpy_runtime::log::takeover::take_over;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

// A folder of its own for each test, made empty.
fn scratch(name: &str) -> PathBuf {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "skelpy-store-{}-{name}-{}",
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

fn event(seq: i64, text: &str) -> Value {
    rec(vec![
        ("seq", Value::Int(seq)),
        ("name", Value::text("bump")),
        ("args", Value::List(vec![Value::text(text)].into())),
    ])
}

fn events(from: i64, to: i64) -> Vec<Value> {
    (from..=to).map(|seq| event(seq, &"x".repeat(usize::try_from(seq).expect("a count") * 3))).collect()
}

// Whether a value holds a person's value as it is, which the log keeps sealed.
fn holds_personal(value: &Value) -> bool {
    match value {
        Value::Personal(_) => true,
        Value::List(items) => items.iter().any(holds_personal),
        Value::Rec(rec) => rec.values().iter().any(holds_personal),
        Value::Some(inner) => holds_personal(inner),
        _ => false,
    }
}

fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("a folder");
    for entry in fs::read_dir(from).expect("a folder") {
        let path = entry.expect("an entry").path();
        let into = to.join(path.file_name().expect("a name"));
        if path.is_dir() {
            copy_tree(&path, &into);
        } else {
            fs::copy(&path, &into).expect("a copy");
        }
    }
}

#[test]
fn what_is_appended_reads_back_and_each_event_by_its_number() {
    let dir = scratch("append").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(400);
    let all = events(1, 60);
    for commit in all.chunks(7) {
        store.append(commit).expect("an append");
        store.sync().expect("a sync");
    }
    assert!(fs::read_dir(dir.join("segments")).expect("segments").count() > 4, "the store began several segments");
    assert_eq!(store.event(1).expect("a read"), Some(all[0].clone()));
    assert_eq!(store.event(33).expect("a read"), Some(all[32].clone()));
    assert_eq!(store.event(60).expect("a read"), Some(all[59].clone()));
    assert_eq!(store.event(61).expect("a read"), None);
    drop(store);
    let (store, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!((opened.root, opened.frames, opened.cut, opened.checkpoint), (root(), all.clone(), None, None));
    assert_eq!(store.next(), 61);
    assert_eq!(store.event(17).expect("a read"), Some(all[16].clone()));
}

#[test]
fn a_crash_at_any_byte_loses_the_commit_it_cut_and_nothing_before_it() {
    let base = scratch("crash");
    let dir = base.join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    store.append(&events(1, 3)).expect("an append");
    store.sync().expect("a sync");
    let segment = dir.join("segments").join(format!("{:016}.seg", 1));
    let whole = fs::read(&segment).expect("the segment").len();
    store.append(&events(4, 5)).expect("an append");
    store.sync().expect("a sync");
    drop(store);
    let full = fs::read(&segment).expect("the segment");
    for len in whole..full.len() {
        let copy = base.join(format!("cut-{len}"));
        copy_tree(&dir, &copy);
        fs::write(copy.join("segments").join(format!("{:016}.seg", 1)), &full[..len]).expect("a write");
        let (_, opened) =
            Store::open(&copy, Reading::FromCheckpoint).unwrap_or_else(|err| panic!("cut at {len}: {err}"));
        // The commit of events 4 and 5 was one write: what of it reads is whole frames, and the rest is cut.
        assert!(opened.frames.len() >= 3 && opened.frames[..3] == events(1, 3)[..], "cut at {len}");
        // What was cut is the bytes after the last whole frame, and only those.
        let read: usize = opened.frames[3..].iter().map(|value| 8 + encode(value).expect("bytes").len()).sum();
        let cut = opened.cut.as_ref().map_or(0, |cut| usize::try_from(cut.bytes).expect("a length"));
        assert_eq!(whole + read + cut, len, "cut at {len}");
        let (_, again) = Store::open(&copy, Reading::FromCheckpoint).expect("it opens again");
        assert_eq!(again.cut, None, "a cut is made once, at {len}");
        fs::remove_dir_all(&copy).expect("a removal");
    }
}

// A frame that does not read with a write after it is damage: the write after it began when every frame before it
// was on the disk, so no crash cut the frame. The log is not opened, and nothing of it is cut away.
#[test]
fn damage_is_said_and_not_read_past() {
    let dir = scratch("damage").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    store.append(&events(1, 5)).expect("an append");
    store.append(&events(6, 6)).expect("an append");
    store.sync().expect("a sync");
    drop(store);
    let segment = dir.join("segments").join(format!("{:016}.seg", 1));
    let mut bytes = fs::read(&segment).expect("the segment");
    bytes[30] ^= 0xFF;
    fs::write(&segment, &bytes).expect("a write");
    assert!(matches!(Store::open(&dir, Reading::FromCheckpoint), Err(Trouble::Damage(_))));
    assert_eq!(fs::read(&segment).expect("the segment"), bytes);
}

// A disk writes the parts of a write in any order, so what a crash left of the last write may be whole after a part
// that is not: with any of the parts of the write missing, the log opens with the frames before the first one that
// does not read, and with the write before it whole.
#[test]
fn a_crash_that_left_any_parts_of_the_last_write_loses_that_write_from_the_first_part_missing() {
    const PART: usize = 64;
    let base = scratch("parts");
    let dir = base.join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    store.append(&events(1, 3)).expect("an append");
    store.sync().expect("a sync");
    let segment = dir.join("segments").join(format!("{:016}.seg", 1));
    let whole = fs::read(&segment).expect("the segment").len();
    store.append(&events(4, 9)).expect("an append");
    store.sync().expect("a sync");
    drop(store);
    let full = fs::read(&segment).expect("the segment");
    let parts = (full.len() - whole).div_ceil(PART);
    assert!((3..12).contains(&parts), "the write is of a few parts: {parts}");
    // Each set of parts that reached the disk but the set of all of them: the others are as the disk had them, zeros.
    for reached in 0..(1u32 << parts) - 1 {
        let mut left = full.clone();
        for part in (0..parts).filter(|part| reached & (1 << part) == 0) {
            let from = whole + part * PART;
            left[from..(from + PART).min(full.len())].fill(0);
        }
        let copy = base.join(format!("left-{reached}"));
        copy_tree(&dir, &copy);
        fs::write(copy.join("segments").join(format!("{:016}.seg", 1)), &left).expect("a write");
        let (_, opened) =
            Store::open(&copy, Reading::FromCheckpoint).unwrap_or_else(|err| panic!("parts {reached:b}: {err}"));
        // What is kept of the write is its frames before the first one that a missing part took bytes of.
        let mut at = whole;
        let kept = events(4, 9)
            .iter()
            .take_while(|value| {
                let from = at;
                at += 8 + encode(value).expect("bytes").len();
                left[from..at] == full[from..at]
            })
            .count();
        let read = 3 + kept;
        assert_eq!(opened.frames, events(1, 9)[..read], "parts {reached:b}");
        let (mut store, again) = Store::open(&copy, Reading::FromCheckpoint).expect("it opens again");
        assert_eq!((again.cut, again.frames.len()), (None, read), "parts {reached:b}");
        // The next write follows the frames kept.
        let next = i64::try_from(read).expect("a count") + 1;
        store.append(&events(next, next)).expect("an append");
        store.sync().expect("a sync");
        drop(store);
        let (_, after) = Store::open(&copy, Reading::FromCheckpoint).expect("it opens after a write");
        assert_eq!(after.frames, events(1, next), "parts {reached:b}");
        fs::remove_dir_all(&copy).expect("a removal");
    }
}

#[test]
fn a_log_copied_without_its_empty_folder_of_checkpoints_opens_and_keeps_the_next_one() {
    let dir = scratch("no-checkpoints").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    store.append(&events(1, 3)).expect("an append");
    store.sync().expect("a sync");
    drop(store);
    fs::remove_dir(dir.join("checkpoints")).expect("an empty folder");
    let (_, looked) = Store::open(&dir, Reading::Look).expect("it is read");
    assert_eq!(looked.frames, events(1, 3));
    assert!(!dir.join("checkpoints").exists());
    let (mut store, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!(opened.frames, events(1, 3));
    let value = rec(vec![("k", Value::text("checkpoint")), ("seq", Value::Int(3))]);
    store.checkpoint(&Checkpoint { n: 3, seq: 3, value }).expect("a checkpoint");
    drop(store);
    let (_, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!((opened.checkpoint.map(|checkpoint| checkpoint.n), opened.frames.len()), (Some(3), 0));
}

#[test]
fn the_last_two_checkpoints_are_kept_and_one_that_does_not_read_is_passed_over() {
    let dir = scratch("checkpoint").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    let all = events(1, 30);
    for (at, commit) in all.chunks(10).enumerate() {
        store.append(commit).expect("an append");
        store.sync().expect("a sync");
        let n = (at as u64 + 1) * 10;
        let value = rec(vec![("k", Value::text("checkpoint")), ("seq", Value::Int(i64::try_from(n).expect("a seq")))]);
        store.checkpoint(&Checkpoint { n, seq: n, value }).expect("a checkpoint");
    }
    store.append(&events(31, 32)).expect("an append");
    store.sync().expect("a sync");
    drop(store);
    assert_eq!(fs::read_dir(dir.join("checkpoints")).expect("checkpoints").count(), 2);
    let (_, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!(opened.checkpoint.as_ref().map(|checkpoint| checkpoint.n), Some(30));
    assert_eq!(opened.frames, events(31, 32));
    let last = dir.join("checkpoints").join(format!("{:016}.ckp", 30));
    let mut bytes = fs::read(&last).expect("the checkpoint");
    let end = bytes.len() - 6;
    bytes[end] ^= 1;
    fs::write(&last, bytes).expect("a write");
    let (_, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!(opened.checkpoint.as_ref().map(|checkpoint| checkpoint.n), Some(20));
    assert_eq!(opened.frames, events(21, 32));
}

// A checkpoint larger than the piece a large file is written and taken away by is kept as a small one is: it reads
// back whole, and the third takes the first away, whose room is given back a piece at a time. One that has a second
// name, as the archive gives a checkpoint it keeps, is whole under that name after.
#[test]
fn checkpoints_of_several_pieces_read_back_whole_and_are_kept_two_at_a_time() {
    let dir = scratch("large-checkpoint").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    let large = |n: u64| {
        let rows: Vec<Value> =
            (0..100_000).map(|row| Value::text(format!("crate {row} of the load {n}, by the door"))).collect();
        rec(vec![("k", Value::text("checkpoint")), ("rows", Value::List(rows.into()))])
    };
    for n in [10u64, 20, 30] {
        let last = i64::try_from(n).expect("a seq");
        store.append(&events(last - 9, last)).expect("an append");
        store.sync().expect("a sync");
        store.checkpoint(&Checkpoint { n, seq: n, value: large(n) }).expect("a checkpoint");
        let written = dir.join("checkpoints").join(format!("{n:016}.ckp"));
        assert!(fs::metadata(&written).expect("it is there").len() > 3 << 20);
        let (_, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
        let read = opened.checkpoint.expect("a checkpoint");
        assert!((read.n, &read.value) == (n, &large(n)), "the checkpoint at {n}");
        if n == 10 {
            fs::hard_link(&written, dir.join("kept.ckp")).expect("a second name");
        }
    }
    drop(store);
    // What gives the room of the first back had the time to: it gave none of it.
    std::thread::sleep(std::time::Duration::from_millis(200));
    let first = fs::read(dir.join("kept.ckp")).expect("the first checkpoint, under its second name");
    fs::write(dir.join("checkpoints").join(format!("{:016}.ckp", 40)), &first).expect("a write");
    let (_, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert!(opened.checkpoint.is_some_and(|read| (read.n, &read.value) == (10, &large(10))), "the first is whole");
    fs::remove_file(dir.join("checkpoints").join(format!("{:016}.ckp", 40))).expect("it goes");
    let mut kept: Vec<String> = fs::read_dir(dir.join("checkpoints"))
        .expect("checkpoints")
        .map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned())
        .collect();
    kept.sort();
    assert_eq!(kept, [format!("{:016}.ckp", 20), format!("{:016}.ckp", 30)]);
}

// A checkpoint whose writing a stop cut is left under a name nothing reads, as large as it had become: the next one
// written takes it away.
#[test]
fn what_a_stop_left_of_a_checkpoint_as_it_was_written_goes_with_the_next() {
    let dir = scratch("half-checkpoint").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store");
    store.append(&events(1, 20)).expect("an append");
    store.sync().expect("a sync");
    let state = |n: u64| Checkpoint { n, seq: n, value: rec(vec![("k", Value::text("checkpoint"))]) };
    let held = || -> Vec<String> {
        let mut held: Vec<String> = fs::read_dir(dir.join("checkpoints"))
            .expect("checkpoints")
            .map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned())
            .collect();
        held.sort();
        held
    };
    // The file is made, and its bytes are refused.
    refuse(Some(Refusal::From(2)));
    assert!(store.checkpoint(&state(10)).is_err());
    refuse(None);
    assert_eq!(held(), [format!("{:016}.ckp.tmp", 10)]);
    store.checkpoint(&state(20)).expect("a checkpoint");
    assert_eq!(held(), [format!("{:016}.ckp", 20)]);
    let (_, opened) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    assert_eq!(opened.checkpoint.map(|read| read.n), Some(20));
}

#[test]
fn an_index_that_is_not_there_or_out_of_date_is_made_again_from_its_segment() {
    let dir = scratch("index").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(300);
    store.append(&events(1, 30)).expect("an append");
    store.append(&events(31, 40)).expect("an append");
    store.sync().expect("a sync");
    let first = dir.join("segments").join(format!("{:016}.idx", 1));
    let held = fs::read(&first).expect("the index of the first segment");
    // As a stop between a forget's segment and its index leaves it: not there, then with places that are not the events'.
    fs::remove_file(&first).expect("a removal");
    assert_eq!(store.event(2).expect("a read"), Some(event(2, &"x".repeat(6))));
    assert_eq!(fs::read(&first).expect("made again"), held);
    let mut wrong = held.clone();
    wrong[8..16].copy_from_slice(&999u64.to_le_bytes());
    fs::write(&first, &wrong).expect("an index out of date");
    assert_eq!(store.event(1).expect("a read"), Some(event(1, &"x".repeat(3))));
    assert_eq!(fs::read(&first).expect("made again"), held);
    assert_eq!(store.event(41).expect("a read"), None);
}

// An index that a store has open and finds out of date is made again once, and the one made is read from then on: the
// store lets go of the one it had open, which is no longer the file beside the segment. Here the time of the index made
// again is set back, and a later read leaves it as it is; an index made again at each read would be of now.
#[test]
fn an_index_made_again_is_the_one_read_from_then_on() {
    let dir = scratch("index-once").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(300);
    store.append(&events(1, 30)).expect("an append");
    store.append(&events(31, 40)).expect("an append");
    store.sync().expect("a sync");
    let first = dir.join("segments").join(format!("{:016}.idx", 1));
    let held = fs::read(&first).expect("the index of the first segment");
    // The store opens the index, and keeps it open.
    assert_eq!(store.event(2).expect("a read"), Some(event(2, &"x".repeat(6))));
    let mut wrong = held.clone();
    wrong[8..16].copy_from_slice(&999u64.to_le_bytes());
    fs::write(&first, &wrong).expect("an index out of date");
    assert_eq!(store.event(1).expect("a read"), Some(event(1, &"x".repeat(3))));
    assert_eq!(fs::read(&first).expect("made again"), held);
    let long_ago = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let made = fs::File::options().write(true).open(&first).expect("the index made");
    made.set_modified(long_ago).expect("its time set back");
    drop(made);
    assert_eq!(store.event(1).expect("a read"), Some(event(1, &"x".repeat(3))));
    assert_eq!(store.event(2).expect("a read"), Some(event(2, &"x".repeat(6))));
    let written = fs::metadata(&first).expect("the index").modified().expect("its time");
    assert_eq!(written, long_ago, "the index was made again at a later read");
}

// One event of a full segment is found by two entries of its index, the first and its own, where no event was removed
// before it: the rest of the index is not read, so what an event costs does not grow with its segment. Here the rest
// says nothing right, and the index is not made again, as it would be had an entry read not been the event's.
#[test]
fn an_event_of_a_full_segment_is_found_by_its_own_entry_of_the_index() {
    let dir = scratch("own-entry").join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(300);
    store.append(&events(1, 30)).expect("an append");
    store.append(&events(31, 40)).expect("an append");
    store.sync().expect("a sync");
    let first = dir.join("segments").join(format!("{:016}.idx", 1));
    let held = fs::read(&first).expect("the index of the first segment");
    assert_eq!(held.len(), 30 * 16);
    for seq in [1u8, 2, 17, 30] {
        let mut only = vec![0xFF; held.len()];
        only[..16].copy_from_slice(&held[..16]);
        let own = (usize::from(seq) - 1) * 16;
        only[own..own + 16].copy_from_slice(&held[own..own + 16]);
        fs::write(&first, &only).expect("an index of two entries");
        let text = "x".repeat(usize::from(seq) * 3);
        assert_eq!(store.event(u64::from(seq)).expect("a read"), Some(event(i64::from(seq), &text)));
        assert_eq!(fs::read(&first).expect("the index"), only, "the index of event {seq} was made again");
    }
}

#[test]
fn a_copy_opens_as_the_store() {
    let base = scratch("copy");
    let dir = base.join("app.sky.log");
    let mut store = Store::create(&dir, &root()).expect("a store").with_segment_bytes(500);
    store.append(&events(1, 30)).expect("an append");
    store.sync().expect("a sync");
    store.copy_to(&base.join("copy.log")).expect("a copy");
    let (_, original) = Store::open(&dir, Reading::FromCheckpoint).expect("it opens");
    let (_, copy) = Store::open(&base.join("copy.log"), Reading::FromCheckpoint).expect("the copy opens");
    assert_eq!(original, copy);
}

#[test]
fn a_key_is_deleted_where_it_is() {
    let path = scratch("keys").join("keys");
    let mut keys = KeyFile::open(&path).expect("the keys");
    keys.insert("00000000000000000000000001000000", &[7; 32], 0).expect("a key");
    keys.insert("00000000000000000000000002000000@1700000000000", &[9; 32], 0).expect("a key");
    keys.sync().expect("a sync");
    drop(keys);
    let mut keys = KeyFile::open(&path).expect("the keys");
    assert_eq!(keys.keys().subjects().len(), 2);
    keys.delete(&["00000000000000000000000001000000"]).expect("a delete");
    let bytes = fs::read(&path).expect("the file");
    assert!(bytes[..SLOT].iter().all(|byte| *byte == 0), "the slot is zeros where the key was");
    assert!(!bytes.windows(32).any(|window| window == [7; 32]), "the key is nowhere in the file");
    drop(keys);
    let keys = KeyFile::open(&path).expect("the keys");
    assert_eq!(keys.keys().subjects(), vec!["00000000000000000000000002000000@1700000000000"]);
}

#[test]
fn every_log_the_first_build_wrote_is_taken_over() {
    let root_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let record = fs::read_to_string(root_dir.join("conformance/spec/logs.jsonl")).expect("the record");
    for line in record.lines().filter(|line| !line.is_empty()) {
        let line = parse_json(line).expect("JSON");
        let Json::Object(fields) = &line else { panic!("a record") };
        let text = |name: &str| {
            fields.iter().find(|(key, _)| key == name).and_then(|(_, value)| match value {
                Json::Text(text) => Some(text.clone()),
                _ => None,
            })
        };
        let log = text("log").expect("a log");
        let base = scratch("take");
        let at = base.join("app.sky.log");
        for suffix in ["", "-wal", ".keys"] {
            let from = root_dir.join(format!("{log}{suffix}"));
            if from.exists() {
                fs::copy(&from, base.join(format!("app.sky.log{suffix}"))).expect("a copy");
            }
        }
        let old = read_old(&at).expect("the old log");
        let scanned =
            if framed(&old.bytes) { scan_frames(&old.bytes) } else { Ok(legacy_frames(&old.bytes)) }.expect("it reads");
        // The old log opened with its keys: those beside it, and those a log of format 3 kept in itself.
        let mut old_keys = Keys::new();
        for subject in old.keys.subjects() {
            old_keys.adopt(subject, old.keys.get(subject).expect("a key"), 0);
        }
        if let Some(Value::Rec(inside)) = scanned.values[0].field("keys") {
            for (subject, key) in &inside.fields() {
                if let Value::Text(key) = key {
                    old_keys.adopt(subject, key, 0);
                }
            }
        }
        let mut sum = Sha256::new();
        for value in &scanned.values {
            let bytes = encode(&open_value(value, &old_keys, 0).expect("it opens")).expect("bytes");
            sum.update(u32::try_from(bytes.len()).expect("a length").to_le_bytes());
            sum.update(&bytes);
        }
        assert_eq!(Some(sum.hex()), text("opened"), "{log}");
        let old_root = &scanned.values[0];
        let again = !matches!(old_root.field("format"), Some(Value::Int(4)));
        let taken = take_over(&at).expect("it is taken over").expect("a log to take over");
        let events: Vec<&Value> = scanned.values[1..].iter().filter(|value| frame_kind(value).is_empty()).collect();
        assert_eq!(taken.frames, events.len() + 1, "{log}");
        assert!(at.is_dir() && taken.kept.is_file() && !base.join("app.sky.log.keys").exists(), "{log}");
        let (_, opened) = Store::open(&at, Reading::FromCheckpoint).expect("the store opens");
        let from = opened.checkpoint.as_ref().map_or(0, |checkpoint| usize::try_from(checkpoint.n).expect("a place"));
        // A log of today's format keeps its checkpoints; one of an earlier format is written again, and keeps none.
        let last = old.checkpoints.last().map_or(0, |checkpoint| usize::try_from(checkpoint.n).expect("a place"));
        assert_eq!(from, if again { 0 } else { last }, "{log}");
        // The root is the old one in today's format: with a salt of its own, and without the keys it kept in itself.
        let root = &opened.root;
        assert_eq!(root.field("format"), Some(&Value::Int(4)), "{log}");
        assert!(root.field("keys").is_none(), "{log}");
        for (name, value) in match old_root {
            Value::Rec(rec) => rec.fields(),
            _ => Vec::new(),
        } {
            match &*name {
                "keys" | "format" => {}
                "salt" if again => {
                    let Some(Value::Text(salt)) = root.field("salt") else { panic!("{log}: a salt") };
                    assert!(salt.len() == 32 && Some(&value) != root.field("salt"), "{log}");
                }
                _ => assert_eq!(root.field(&name), Some(&value), "{log}: {name}"),
            }
        }
        // Each event opens with the keys of the store as it opened with the old ones, sealed now if it was not.
        let keys = KeyFile::open(&at.join("keys")).expect("the keys");
        assert_eq!(opened.frames.len(), events.len() - from, "{log}");
        for (taken, event) in opened.frames.iter().zip(&events[from..]) {
            let as_was = open_value(event, &old_keys, 0).expect("it opens");
            assert_eq!(open_value(taken, keys.keys(), 0).expect("it opens"), as_was, "{log}");
            assert!(!holds_personal(taken), "{log}: a person's value as it is");
        }
        fs::remove_dir_all(&base).expect("a removal");
    }
}

#[test]
fn the_people_of_the_devices_are_taken_over_by_the_hash_of_their_tokens() {
    // A log of format 2 in the file: one device in its root by its token, from before tokens were hashed, and a person
    // who came after it was last written whole, with the identity handed out after them.
    let base = scratch("devices");
    let at = base.join("app.sky.log");
    let anna = Value::Id([1; 16]);
    let bruno = Value::Id([2; 16]);
    let old_token = "0123456789abcdef0123456789abcdef";
    let new_hash = sha256_hex("skelpy-account\0fedcba9876543210fedcba9876543210");
    let root = rec(vec![
        ("k", Value::text("skelpy-log")),
        ("salt", Value::text("")),
        ("format", Value::Int(2)),
        ("seq", Value::Int(0)),
        ("next", Value::Int(3)),
        ("accounts", rec(vec![(old_token, anna.clone())])),
    ]);
    let came = rec(vec![
        ("k", Value::text("account")),
        ("token", Value::text(new_hash.as_str())),
        ("id", bruno.clone()),
        ("next", Value::Int(7)),
    ]);
    let mut bytes = b"SKL3".to_vec();
    bytes.extend_from_slice(&1u32.to_le_bytes());
    for value in [&root, &came, &event(1, "x")] {
        bytes.extend_from_slice(&frame(&encode(value).expect("bytes"), None));
    }
    fs::write(&at, &bytes).expect("the old log");
    take_over(&at).expect("it is taken over").expect("a log to take over");
    let (_, opened) = Store::open(&at, Reading::Whole).expect("the store opens");
    let old_hash = sha256_hex(format!("skelpy-account\0{old_token}"));
    let mut accounts = vec![(old_hash.as_str(), anna), (new_hash.as_str(), bruno)];
    accounts.sort_by(|a, b| a.0.cmp(b.0));
    assert_eq!(opened.root.field("accounts"), Some(&rec(accounts)));
    assert_eq!(opened.root.field("next"), Some(&Value::Int(7)));
    assert_eq!(opened.frames, vec![event(1, "x")]);
    let Some(Value::Text(salt)) = opened.root.field("salt") else { panic!("a salt") };
    assert_eq!(salt.len(), 32);
    fs::remove_dir_all(&base).expect("a removal");
}

#[test]
fn a_checkpoint_is_taken_over_at_the_frame_it_was_of() {
    // A log of SQLite of today's format, whose first frame after the root is a person who came, and whose checkpoint
    // is of the event after: in the store, where that person is in the root, it is of one frame less.
    let base = scratch("checkpoint-place");
    let at = base.join("app.sky.log");
    let salt = [7u8; 16];
    let root = rec(vec![
        ("k", Value::text("skelpy-log")),
        ("salt", Value::text(skelpy_core::value::hex(&salt).as_str())),
        ("format", Value::Int(4)),
        ("seq", Value::Int(0)),
        ("next", Value::Int(1)),
    ]);
    let came = rec(vec![
        ("k", Value::text("account")),
        ("token", Value::text(sha256_hex("skelpy-account\0token").as_str())),
        ("id", Value::Id([3; 16])),
        ("next", Value::Int(2)),
    ]);
    let checkpoint = rec(vec![("k", Value::text("checkpoint")), ("seq", Value::Int(2))]);
    let db = rusqlite::Connection::open(&at).expect("a database");
    db.execute_batch(
        "CREATE TABLE root (id INTEGER PRIMARY KEY CHECK (id = 1), frame BLOB NOT NULL, committed INTEGER NOT NULL);
         CREATE TABLE frames (n INTEGER PRIMARY KEY, frame BLOB NOT NULL, seq INTEGER);
         CREATE INDEX frames_seq ON frames (seq);
         CREATE TABLE checkpoints (n INTEGER PRIMARY KEY, seq INTEGER NOT NULL, frame BLOB NOT NULL);",
    )
    .expect("the tables");
    let bytes = |value: &Value, salt: Option<&[u8]>| frame(&encode(value).expect("bytes"), salt);
    db.execute("INSERT INTO root VALUES (1, ?1, 2)", [bytes(&root, None)]).expect("the root");
    for (n, value, seq) in [(1, &came, None), (2, &event(1, "a"), Some(1)), (3, &event(2, "b"), Some(2))] {
        db.execute("INSERT INTO frames VALUES (?1, ?2, ?3)", rusqlite::params![n, bytes(value, Some(&salt)), seq])
            .expect("a frame");
    }
    db.execute("INSERT INTO checkpoints VALUES (3, 2, ?1)", [bytes(&checkpoint, None)]).expect("the checkpoint");
    drop(db);
    take_over(&at).expect("it is taken over").expect("a log to take over");
    let (_, opened) = Store::open(&at, Reading::FromCheckpoint).expect("the store opens");
    let held = opened.checkpoint.expect("the checkpoint");
    assert_eq!((held.n, held.seq), (2, 2));
    assert!(opened.frames.is_empty());
    let (_, whole) = Store::open(&at, Reading::Whole).expect("the store opens");
    assert_eq!(whole.frames, vec![event(1, "a"), event(2, "b")]);
    assert_eq!(whole.root.field("next"), Some(&Value::Int(2)));
    fs::remove_dir_all(&base).expect("a removal");
}

#[test]
fn a_taking_over_that_stopped_after_the_old_log_was_set_aside_is_finished() {
    let base = scratch("finish");
    let at = base.join("app.sky.log");
    let mut bytes = b"SKL3".to_vec();
    bytes.extend_from_slice(&1u32.to_le_bytes());
    let salt: Vec<u8> = (0..16u8).map(|at| at * 0x11).collect();
    bytes.extend_from_slice(&frame(&encode(&root()).expect("bytes"), None));
    bytes.extend_from_slice(&frame(&encode(&event(1, "x")).expect("bytes"), Some(&salt)));
    fs::write(&at, &bytes).expect("the old log");
    let old_keys = || {
        let db = rusqlite::Connection::open(base.join("app.sky.log.keys")).expect("the old keys");
        db.execute_batch(
            "CREATE TABLE IF NOT EXISTS keys (subject TEXT PRIMARY KEY, key TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS forgets (subject TEXT PRIMARY KEY, seq INTEGER NOT NULL);",
        )
        .expect("its tables");
    };
    old_keys();
    take_over(&at).expect("it is taken over").expect("a log to take over");
    assert!(!base.join("app.sky.log.keys").exists());
    // As if the process stopped after the old log was set aside: the store not yet in its place, the old keys there.
    fs::rename(&at, base.join("app.sky.log.new")).expect("a rename");
    old_keys();
    assert_eq!(take_over(&at), Ok(None));
    assert!(at.is_dir() && !base.join("app.sky.log.new").exists() && !base.join("app.sky.log.keys").exists());
    let (_, opened) = Store::open(&at, Reading::Whole).expect("the store opens");
    assert_eq!(opened.frames, vec![event(1, "x")]);
    // As if it stopped after the store was in its place, before the old keys were deleted.
    old_keys();
    assert_eq!(take_over(&at), Ok(None));
    assert!(!base.join("app.sky.log.keys").exists());
    fs::remove_dir_all(&base).expect("a removal");
}

// A log of format 3 in the file, with a value of each person as it is: what a copy of the first build was.
fn copy_of_format_3(path: &Path, people: &[[u8; 16]]) {
    copy_that_forgot(path, people, &[]);
}

// A copy in the file form of the first build, each person with an event that holds a value of theirs, whose root
// names some of them forgotten.
fn copy_that_forgot(path: &Path, people: &[[u8; 16]], forgot: &[[u8; 16]]) {
    let mut root = vec![
        ("k", Value::text("skelpy-log")),
        ("salt", Value::text("00112233445566778899aabbccddeeff")),
        ("format", Value::Int(3)),
        ("seq", Value::Int(0)),
        ("next", Value::Int(1)),
    ];
    if !forgot.is_empty() {
        let named: Vec<Value> =
            forgot.iter().map(|person| Value::text(skelpy_core::value::hex(person).as_str())).collect();
        root.push(("forgotten", Value::List(named.into())));
    }
    let root = rec(root);
    let salt: Vec<u8> = (0..16u8).map(|at| at * 0x11).collect();
    let mut bytes = b"SKL3".to_vec();
    bytes.extend_from_slice(&u32::try_from(people.len()).expect("a count").to_le_bytes());
    bytes.extend_from_slice(&frame(&encode(&root).expect("bytes"), None));
    for (at, person) in people.iter().enumerate() {
        let seq = i64::try_from(at).expect("a number") + 1;
        let value = personal(*person, &format!("note {seq}"));
        let event = rec(vec![
            ("seq", Value::Int(seq)),
            ("name", Value::text("write")),
            ("args", Value::List(vec![value].into())),
        ]);
        bytes.extend_from_slice(&frame(&encode(&event).expect("bytes"), Some(&salt)));
    }
    fs::write(path, &bytes).expect("the copy");
}

fn personal(person: [u8; 16], text: &str) -> Value {
    Value::Personal(std::sync::Arc::new(skelpy_core::value::Personal {
        subject: Value::Id(person),
        value: Value::text(text),
        until: None,
        readers: Vec::new(),
    }))
}

// The values of the people in the events of a store, each opened with its keys.
fn values_of(log: &Path) -> Vec<Value> {
    let (_, opened) = Store::open(log, Reading::Whole).expect("the store opens");
    let keys = KeyFile::open(&log.join("keys")).expect("the keys");
    opened
        .frames
        .iter()
        .map(|frame| {
            assert!(!holds_personal(frame), "a person's value as it is");
            open_value(frame, keys.keys(), 0).expect("it opens").field("args").expect("its arguments").items()[0]
                .clone()
        })
        .collect()
}

#[test]
fn a_copy_of_the_first_build_is_put_back_sealed_and_gives_back_no_one_forgotten() {
    use skelpy_runtime::log::restore::{Keep, restore};
    let (anna, bruno) = ([1u8; 16], [2u8; 16]);
    // Into a log that has none: each person's value comes back, sealed with a key the log keeps.
    let base = scratch("restore-new");
    let copy = base.join("copy.log");
    copy_of_format_3(&copy, &[anna, bruno]);
    let log = base.join("app.sky.log");
    restore(&log, &copy, Keep::Lacked).expect("it is put back");
    assert_eq!(values_of(&log), vec![personal(anna, "note 1"), personal(bruno, "note 2")]);
    // A copy whose own root names anna forgotten, while an event of it still holds her value: it is not given back,
    // and she is given no key.
    let base = scratch("restore-own");
    let copy = base.join("copy.log");
    copy_that_forgot(&copy, &[anna, bruno], &[anna]);
    let log = base.join("app.sky.log");
    restore(&log, &copy, Keep::Lacked).expect("it is put back");
    assert_eq!(values_of(&log), vec![Value::Forgotten, personal(bruno, "note 2")]);
    let keys = KeyFile::open(&log.join("keys")).expect("the keys");
    assert_eq!(keys.keys().subjects(), vec![skelpy_core::value::hex(&bruno).as_str()]);
    drop(keys);
    // Into a log that has forgotten anna since: her value stays forgotten, and she has no key; bruno's opens with his.
    let base = scratch("restore-forgotten");
    let log = base.join("app.sky.log");
    let root = rec(vec![
        ("k", Value::text("skelpy-log")),
        ("salt", Value::text("00112233445566778899aabbccddeeff")),
        ("format", Value::Int(4)),
        ("seq", Value::Int(0)),
        ("forgotten", Value::List(vec![Value::text(skelpy_core::value::hex(&anna).as_str())].into())),
    ]);
    drop(Store::create(&log, &root).expect("a store"));
    let mut keys = KeyFile::open(&log.join("keys")).expect("the keys");
    keys.insert(&skelpy_core::value::hex(&bruno), &[9; 32], 0).expect("a key");
    keys.sync().expect("durable");
    drop(keys);
    let copy = base.join("copy.log");
    copy_of_format_3(&copy, &[anna, bruno]);
    restore(&log, &copy, Keep::Lacked).expect("it is put back");
    assert_eq!(values_of(&log), vec![Value::Forgotten, personal(bruno, "note 2")]);
    let keys = KeyFile::open(&log.join("keys")).expect("the keys");
    assert_eq!(keys.keys().subjects(), vec![skelpy_core::value::hex(&bruno).as_str()]);
    assert_eq!(keys.keys().get(&skelpy_core::value::hex(&bruno)), Some(skelpy_core::value::hex(&[9; 32]).as_str()));
    // Into a log that forgot anna at its event 5 and found her again since, so that she holds a key made after: the
    // copy is of events before her forget, and what it holds of her is what the forget cleared. It is not sealed
    // with the key she was given since, which seals nothing of the copy and is hers for what she gives next, and the
    // root says her forgotten by the copy's last event.
    let base = scratch("restore-returned");
    let log = base.join("app.sky.log");
    let said = |people: &[([u8; 16], i64)]| {
        let pair = |(person, seq): &([u8; 16], i64)| {
            Value::List(vec![Value::text(skelpy_core::value::hex(person).as_str()), Value::Int(*seq)].into())
        };
        Value::List(people.iter().map(pair).collect::<Vec<_>>().into())
    };
    let root = rec(vec![
        ("k", Value::text("skelpy-log")),
        ("salt", Value::text("00112233445566778899aabbccddeeff")),
        ("format", Value::Int(4)),
        ("seq", Value::Int(6)),
        ("forgotten", said(&[])),
        ("returned", said(&[(anna, 5)])),
    ]);
    drop(Store::create(&log, &root).expect("a store"));
    let mut keys = KeyFile::open(&log.join("keys")).expect("the keys");
    keys.insert(&skelpy_core::value::hex(&anna), &[8; 32], 6).expect("a key");
    keys.insert(&skelpy_core::value::hex(&bruno), &[9; 32], 0).expect("a key");
    keys.sync().expect("durable");
    drop(keys);
    let copy = base.join("copy.log");
    copy_of_format_3(&copy, &[anna, bruno]);
    restore(&log, &copy, Keep::Lacked).expect("it is put back");
    assert_eq!(values_of(&log), vec![Value::Forgotten, personal(bruno, "note 2")]);
    let keys = KeyFile::open(&log.join("keys")).expect("the keys");
    let held = |person: &[u8; 16]| keys.keys().get(&skelpy_core::value::hex(person)).map(str::to_string);
    assert_eq!(
        (held(&anna), held(&bruno)),
        (Some(skelpy_core::value::hex(&[8; 32])), Some(skelpy_core::value::hex(&[9; 32])))
    );
    let root = skelpy_runtime::log::store::read_root(&log).expect("the root");
    assert_eq!((root.field("forgotten"), root.field("returned")), (Some(&said(&[(anna, 2)])), Some(&said(&[]))));
}

#[test]
fn a_copy_is_put_back_over_what_a_restore_that_stopped_left_aside() {
    use skelpy_runtime::log::restore::{Keep, restore};
    let base = scratch("restore-again");
    let log = base.join("app.sky.log");
    let mut store = Store::create(&log, &root()).expect("a store");
    store.append(&events(1, 3)).expect("an append");
    store.sync().expect("a sync");
    let copy = base.join("copy.log");
    store.copy_to(&copy).expect("a copy");
    store.append(&events(4, 6)).expect("an append");
    store.sync().expect("a sync");
    drop(store);
    // What a restore that stopped between the parts left aside.
    fs::create_dir_all(log.join("segments.old")).expect("a folder");
    fs::write(log.join("segments.old").join("x.seg"), b"old").expect("a file");
    fs::write(log.join("root.old"), b"old").expect("a file");
    restore(&log, &copy, Keep::Lacked).expect("it is put back");
    let (_, opened) = Store::open(&log, Reading::Whole).expect("it opens");
    assert_eq!(opened.frames, events(1, 3));
    assert!(!log.join("segments.old").exists() && !log.join("root.old").exists());
}

#[test]
fn one_process_holds_a_store_and_says_where_it_is() {
    let dir = scratch("lock");
    let lock = skelpy_runtime::log::lock::Lock::take(&dir, std::time::Duration::ZERO).expect("the lock");
    lock.announce("{\"pid\":1,\"port\":4000}").expect("said");
    // It says the token of the operator's route: no one but the owner reads it.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = fs::metadata(dir.join("holder")).expect("the holder").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    match skelpy_runtime::log::lock::Lock::take(&dir, std::time::Duration::ZERO) {
        Err(skelpy_runtime::log::lock::Held::By(said)) => {
            assert_eq!(said.as_deref(), Some("{\"pid\":1,\"port\":4000}"));
        }
        _ => panic!("a store has one writer"),
    }
    drop(lock);
    assert!(
        skelpy_runtime::log::lock::Lock::take(&dir, std::time::Duration::ZERO).is_ok(),
        "a lock let go of is taken"
    );
}

#[test]
fn a_look_at_who_holds_a_store_does_not_stand_in_the_way_of_one_that_takes_it() {
    use skelpy_runtime::log::lock::{Lock, holder, serving};
    let dir = scratch("looks");
    let done = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| {
                while !done.load(std::sync::atomic::Ordering::Relaxed) {
                    // A holder is one that says who it is.
                    assert_ne!(holder(&dir).map(|held| held.pid), Some(0));
                }
            });
        }
        for _ in 0..200 {
            let taken = Lock::take(&dir, std::time::Duration::from_secs(20));
            if taken.is_err() {
                done.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            drop(taken.expect("no one holds it"));
        }
        done.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    // One that opens the store is waited for until it says where it answers, or lets go.
    let long = std::time::Duration::from_secs(20);
    let lock = Lock::take(&dir, std::time::Duration::ZERO).expect("the lock");
    std::thread::scope(|scope| {
        let asked = scope.spawn(|| serving(&dir, long));
        std::thread::sleep(std::time::Duration::from_millis(50));
        lock.announce("{\"pid\":1,\"port\":4000}").expect("said");
        assert_eq!(asked.join().expect("it looked").and_then(|held| held.port), Some(4000));
    });
    drop(lock);
    assert_eq!(serving(&dir, long), None);
}

// Between the two owners of a store it was free, and a command that came then took it.
#[test]
fn a_store_given_to_a_new_version_is_taken_by_no_one_else() {
    use skelpy_runtime::log::lock::{Held, Lock, holder, serving};
    let (dir, now) = (scratch("given"), std::time::Duration::ZERO);
    let lock = std::sync::Arc::new(Lock::take(&dir, now).expect("the lock"));
    lock.announce("{\"pid\":1,\"port\":4000}").expect("said");
    let handing = lock.hand().unwrap_or_else(|_| panic!("it is let go of"));
    // A command finds it held by one that does not answer yet, which it waits for, and never takes it.
    let held = holder(&dir).expect("it is held");
    assert_eq!((held.pid, held.port), (i64::from(std::process::id()), None));
    assert!(matches!(Lock::take(&dir, now), Err(Held::By(_))));
    let new = Lock::given(&dir, now).expect("the new version takes it");
    new.announce("{\"pid\":2,\"port\":4001}").expect("said");
    let Ok(Err(handing)) = handing.take_back() else { panic!("the new version holds it") };
    // What the new version says stays when the one before is done.
    drop(handing);
    assert_eq!(serving(&dir, now).and_then(|held| held.port), Some(4001));
    drop(new);
    assert_eq!(holder(&dir), None);
    // One that is not taken is taken back.
    let lock = std::sync::Arc::new(Lock::take(&dir, now).expect("the lock"));
    let handing = lock.hand().unwrap_or_else(|_| panic!("it is let go of"));
    let Ok(Ok(lock)) = handing.take_back() else { panic!("no one holds it") };
    assert!(matches!(Lock::take(&dir, now), Err(Held::By(_))));
    drop(lock);
    assert!(Lock::take(&dir, now).is_ok());
}

// A command that writes to the log holds it a moment, and a server started then said it was open in another process.
#[test]
fn a_store_that_does_not_say_where_it_answers_is_waited_for() {
    use skelpy_runtime::log::lock::{Held, Lock};
    use std::time::{Duration, Instant};
    let dir = scratch("waited");
    let lock = Lock::take(&dir, Duration::ZERO).expect("the lock");
    std::thread::scope(|scope| {
        let waits = scope.spawn(|| Lock::take(&dir, Duration::from_secs(20)));
        std::thread::sleep(Duration::from_millis(100));
        assert!(!waits.is_finished());
        // A server that answers is not waited for.
        lock.announce("{\"pid\":1,\"port\":4000}").expect("said");
        assert!(matches!(waits.join().expect("it looked"), Err(Held::By(_))));
        lock.announce("{\"pid\":1}").expect("said");
        let (began, waits) = (Instant::now(), scope.spawn(|| Lock::take(&dir, Duration::from_secs(20))));
        std::thread::sleep(Duration::from_millis(50));
        drop(lock);
        assert!(waits.join().expect("it looked").is_ok());
        assert!(began.elapsed() < Duration::from_secs(10));
    });
}

// The system lets go of what a killed server held once it has let go of its memory, and `holder` still said where that
// server answered: one started right after it said the log was open in a process that was gone a moment later.
#[test]
fn a_store_held_by_a_server_that_answers_no_more_is_waited_for() {
    use skelpy_runtime::log::lock::{Held, Lock, serving};
    use std::io::{Read as _, Write as _};
    use std::net::{Ipv4Addr, TcpListener};
    use std::time::Duration;
    let (dir, long) = (scratch("killed"), Duration::from_secs(20));
    let port = |listener: &TcpListener| listener.local_addr().expect("its address").port();
    let says = |control: u16| format!("{{\"pid\":1,\"port\":4000,\"control\":{control}}}");
    // One whose port is closed already, and one the system still takes connections for, which no one answers.
    let gone = port(&TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port"));
    let silent = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    for control in [gone, port(&silent)] {
        let killed = fs::File::create(dir.join("lock")).expect("the lock's file");
        killed.lock().expect("the lock");
        fs::write(dir.join("holder"), says(control)).expect("said");
        std::thread::scope(|scope| {
            let (starts, asks) = (scope.spawn(|| Lock::take(&dir, long)), scope.spawn(|| serving(&dir, long)));
            std::thread::sleep(Duration::from_millis(100));
            assert!(!starts.is_finished() && !asks.is_finished());
            // The system lets go of its lock, and what it said stays.
            drop(killed);
            drop(starts.join().expect("it looked").expect("the lock, once the killed one let go of it"));
            assert!(asks.join().expect("it looked").is_none_or(|held| held.port.is_none()));
        });
    }
    // One that answers, whatever it says, is there: it is not waited for.
    let answers = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).expect("a port");
    let lock = Lock::take(&dir, Duration::ZERO).expect("the lock");
    lock.announce(&says(port(&answers))).expect("said");
    std::thread::spawn(move || {
        while let Ok((mut stream, _)) = answers.accept() {
            let _ = stream.read(&mut [0; 256]);
            let _ = stream.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n");
        }
    });
    assert!(matches!(Lock::take(&dir, long), Err(Held::By(_))));
    assert_eq!(serving(&dir, long).and_then(|held| held.port), Some(4000));
}
