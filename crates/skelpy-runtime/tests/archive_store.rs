//! The archive of a store driven directly (docs/spec/log.md, "The archive"), with small segments, so each state a stop
//! can leave is made exactly: what a stop left is finished, or read as finished by what only looks; a retention looks
//! at a segment again only when what it kept depends on changed; an archived event is found in one index; a copy made
//! while a server archives opens; opening a log costs the same however long its archive is; and a store whose slow
//! work is done off the thread that holds it holds the files of one that does it itself.

use skelpy_core::hash::Sha256;
use skelpy_core::log::event::record;
use skelpy_core::log::frame::{Framed, frame_into};
use skelpy_core::value::{Value, hex};
use skelpy_runtime::log::archive::Archive;
use skelpy_runtime::log::find;
use skelpy_runtime::log::store::{Checkpoint, Reading, Store, copy_dir, ready_segments};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn folder(what: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-archive-store-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

fn root() -> Value {
    record(vec![("k", Value::text("skelpy-log")), ("format", Value::Int(4))])
}

fn event(seq: u64) -> Value {
    let seq = i64::try_from(seq).expect("a seq");
    record(vec![
        ("seq", Value::Int(seq)),
        ("name", Value::text("bump")),
        ("time", Value::Int(seq * 1000)),
        ("pad", Value::text("x".repeat(40).as_str())),
    ])
}

fn seq_of(value: &Value) -> u64 {
    match value.field("seq") {
        Some(Value::Int(seq)) => u64::try_from(*seq).expect("a seq"),
        _ => 0,
    }
}

// A store of `events` events in segments of about 300 bytes, a checkpoint each ten events, and, when `archiving`, its
// old segments moved into the archive after each checkpoint, as a server does.
fn store(path: &Path, events: u64, archiving: bool) -> Store {
    let mut store = Store::create(path, &root()).expect("created").with_segment_bytes(300);
    for seq in 1..=events {
        store.append(&[event(seq)]).expect("appended");
        if seq % 10 == 0 {
            store.sync().expect("synced");
            let n = store.next() - 1;
            let value = record(vec![("time", Value::Int(i64::try_from(seq * 1000).expect("t")))]);
            store.checkpoint(&Checkpoint { n, seq, value }).expect("a checkpoint");
            if archiving {
                store.archive_old(false).expect("archived");
            }
        }
    }
    store.sync().expect("synced");
    store
}

fn files(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("the folder")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|found| found == ext))
        .collect();
    out.sort();
    out
}

// --- Crash states -------------------------------------------------------------------------------------------------

// A stop while the very first record of the chain is appended: `SKA1` was written with part of the record. `trim`
// cuts the file to no bytes, and `append` then sees a chain that is there (of no bytes) and writes the record without
// `SKA1`: the next open finds "not a chain", and the log no longer opens.
#[test]
fn a_log_a_stop_left_inside_the_first_record_of_its_chain_opens_and_opens_again() {
    let base = folder("torn-first");
    let path = base.join("app.sky.log");
    drop(store(&path, 60, false));
    let segs = files(&path.join("segments"), "seg");
    assert!(segs.len() > 2, "full segments to archive");
    // The stop inside the first `take`: the segment moved, `SKA1` and 60 bytes of its record written.
    let archive = path.join("archive");
    std::fs::create_dir(&archive).expect("the archive");
    let name = segs[0].file_name().expect("a name").to_owned();
    std::fs::rename(&segs[0], archive.join(&name)).expect("moved");
    let idx = segs[0].with_extension("idx");
    if idx.exists() {
        std::fs::rename(&idx, archive.join(&name).with_extension("idx")).expect("moved");
    }
    let mut chain = b"SKA1".to_vec();
    chain.extend_from_slice(&[1u8; 60]);
    std::fs::write(archive.join("chain"), &chain).expect("written");
    let (first, _) = Store::open(&path, Reading::FromCheckpoint).expect("the first open finishes the stop");
    drop(first);
    let again = Store::open(&path, Reading::FromCheckpoint);
    assert!(
        again.is_ok(),
        "the log opened once, and not again: {}",
        again.err().map(|err| err.to_string()).unwrap_or_default()
    );
    let _ = std::fs::remove_dir_all(&base);
}

// A stop inside the magic of a new chain, `SK`: what a stop left half done is refused as damage instead of finished.
#[test]
fn a_chain_a_stop_left_inside_its_magic_is_begun_again_and_not_refused() {
    let base = folder("torn-magic");
    let path = base.join("app.sky.log");
    drop(store(&path, 60, false));
    let segs = files(&path.join("segments"), "seg");
    let archive = path.join("archive");
    std::fs::create_dir(&archive).expect("the archive");
    std::fs::rename(&segs[0], archive.join(segs[0].file_name().expect("a name"))).expect("moved");
    std::fs::write(archive.join("chain"), b"SK").expect("written");
    let opened = Store::open(&path, Reading::FromCheckpoint);
    assert!(opened.is_ok(), "{}", opened.err().map(|err| err.to_string()).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&base);
}

// A stop between a segment moved into the archive and its record: a server that opens finishes it, but what only
// looks at the log (`check --log`, `skelpy why`, `skelpy person`, `--at`) calls it damage until a server has opened.
#[test]
fn a_segment_moved_before_its_record_reads_when_the_log_is_only_looked_at() {
    let base = folder("look-moved");
    let path = base.join("app.sky.log");
    drop(store(&path, 200, true));
    let segs = files(&path.join("segments"), "seg");
    assert!(segs.len() >= 2);
    let archive = path.join("archive");
    std::fs::rename(&segs[0], archive.join(segs[0].file_name().expect("a name"))).expect("moved");
    let looked = Store::open(&path, Reading::Look);
    assert!(looked.is_ok(), "{}", looked.err().map(|err| err.to_string()).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&base);
}

// A stop in `Archive::remove` after the record of kind 2 and before the segment written beside took its place: a
// server finishes it, but `check_files` (what `World::reading` asks) calls the segment damage.
#[test]
fn a_removal_a_stop_left_before_its_rename_is_not_damage_to_what_looks() {
    let base = folder("look-removed");
    let path = base.join("app.sky.log");
    drop(store(&path, 200, true));
    let (mut store, _) = Store::open(&path, Reading::FromCheckpoint).expect("opens");
    let first = store.archive().expect("an archive").segments()[0].first;
    let seg = path.join("archive").join(format!("{first:016}.seg"));
    let before = std::fs::read(&seg).expect("the segment");
    let removed = store.remove_old(i64::MAX, None, &mut |frame| seq_of(frame) % 2 == 1).expect("removed");
    assert!(removed);
    drop(store);
    let after = std::fs::read(&seg).expect("the segment");
    // The state of the stop: the record appended, the new bytes beside, the old ones in place.
    let pending = path.join("archive").join("pending");
    std::fs::create_dir_all(&pending).expect("a folder");
    std::fs::write(pending.join(format!("{first:016}.seg")), &after).expect("beside");
    std::fs::write(&seg, &before).expect("as it was");
    let (looked, _) = Store::open(&path, Reading::Look).expect("looks");
    let checked = looked.archive().expect("an archive").check_files();
    assert!(checked.is_ok(), "{}", checked.err().map(|err| err.to_string()).unwrap_or_default());
    let _ = std::fs::remove_dir_all(&base);
}

// --- Retention ------------------------------------------------------------------------------------------------------

// Old segments whose events cannot be removed yet (each holds a person's value that still opens) are read and decoded
// whole again at every checkpoint, since only a removal writes a record: the cost of a checkpoint grows with the archive.
#[test]
fn a_segment_with_nothing_to_remove_is_not_read_again_at_each_checkpoint() {
    let base = folder("reread");
    let path = base.join("app.sky.log");
    let mut store = store(&path, 300, true);
    let mut seen = 0usize;
    store
        .remove_old(i64::MAX, None, &mut |_| {
            seen += 1;
            false
        })
        .expect("nothing removed");
    assert!(seen > 0);
    let mut again = 0usize;
    store
        .remove_old(i64::MAX, None, &mut |_| {
            again += 1;
            false
        })
        .expect("nothing removed");
    assert_eq!(again, 0, "the second pass decoded {again} events again of {seen}, though nothing changed");
    let _ = std::fs::remove_dir_all(&base);
}

// A segment events were removed from once is passed over by every later pass that is not a forget's: an event kept
// then because a person's value in it still opened, whose value stops opening without a forget (a value kept for a
// time whose day ended, or a forget whose prune a stop cut after the keys were deleted), is never removed.
#[test]
fn an_event_that_stops_holding_a_person_s_value_is_removed_by_a_later_pass() {
    let base = folder("revisit");
    let path = base.join("app.sky.log");
    let mut store = store(&path, 300, true);
    // The first pass removes the events with nothing personal: here, the odd ones.
    assert!(store.remove_old(i64::MAX, None, &mut |frame| seq_of(frame) % 2 == 1).expect("removed"));
    // Later every event holds nothing that opens.
    let mut asked = 0usize;
    let removed = store
        .remove_old(i64::MAX, None, &mut |_| {
            asked += 1;
            true
        })
        .expect("removed");
    assert!(removed && asked > 0, "the even events, which hold nothing that opens now, are never asked about");
    let _ = std::fs::remove_dir_all(&base);
}

// --- Reading the archive --------------------------------------------------------------------------------------------

// `Store::event` of an event of the archive goes from the newest archived segment back, reading the index of each:
// the records of the chain say each segment's first and last event, so one binary search finds the one segment. Shown by
// taking the indexes away: each index read is made again and written.
#[test]
fn an_archived_event_is_found_by_reading_one_index() {
    let base = folder("event");
    let path = base.join("app.sky.log");
    drop(store(&path, 600, true));
    let archive = path.join("archive");
    let idx = files(&archive, "idx");
    assert!(idx.len() > 20, "{} archived segments", idx.len());
    for file in &idx {
        std::fs::remove_file(file).expect("removed");
    }
    let (store, _) = Store::open(&path, Reading::FromCheckpoint).expect("opens");
    let found = store.event(1).expect("reads").expect("the first event");
    assert_eq!(seq_of(&found), 1);
    let made = files(&archive, "idx").len();
    assert!(made <= 1, "{made} indexes of the archive were read to find one event");
    let _ = std::fs::remove_dir_all(&base);
}

// A store that writes its log keeps open the files it reads single events from, and what it reads is what the disk
// holds all the same, whatever became of a segment since it was read from: each event just appended to the last
// segment, each of more segments than it keeps the files of, in and out of order, each once its segment was moved to
// the archive, and none of those a removal or a retention then took out of the archive, which writes their segments
// again.
#[test]
fn an_event_read_from_files_kept_open_is_the_one_the_disk_holds() {
    type Removal = fn(&mut Store) -> bool;
    let odd = |frame: &Value| seq_of(frame) % 2 == 1;
    let ways: [(&str, Removal); 2] = [
        ("a removal", |store| store.remove_old(i64::MAX, None, &mut |frame| seq_of(frame) % 2 == 1).expect("removed")),
        ("a retention", |store| {
            store.prune(i64::MAX, i64::MIN, &|_| true, &mut |frame| seq_of(frame) % 2 == 1).expect("removed")
        }),
    ];
    let read = |store: &Store, seq: u64| store.event(seq).expect("it reads").as_ref().map(seq_of);
    for (way, remove) in ways {
        let base = folder("kept-open");
        let path = base.join("app.sky.log");
        let mut store = Store::create(&path, &root()).expect("created").with_segment_bytes(300);
        let events = 150;
        for seq in 1..=events {
            store.append(&[event(seq)]).expect("appended");
            assert_eq!(read(&store, seq), Some(seq), "{way}: the event just appended");
        }
        store.sync().expect("synced");
        assert!(files(&path.join("segments"), "seg").len() > 40, "more segments than a store keeps the files of");
        for seq in (1..=events).chain((1..=events).map(|at| 1 + at * 37 % events)) {
            assert_eq!(read(&store, seq), Some(seq), "{way}: event {seq}");
        }
        assert_eq!(read(&store, events + 1), None);
        let n = store.next() - 1;
        let value = record(vec![("time", Value::Int(1000))]);
        store.checkpoint(&Checkpoint { n, seq: events, value }).expect("a checkpoint");
        assert!(store.archive_old(false).expect("archived"));
        let archived = store.archived_until();
        assert!(archived > events / 2 && archived < events, "{archived} events archived");
        for seq in (1..=events).rev() {
            assert_eq!(read(&store, seq), Some(seq), "{way}: event {seq}, once its segment was moved");
        }
        assert!(remove(&mut store), "{way}");
        for seq in 1..=events {
            let kept = !(seq <= archived && odd(&event(seq)));
            assert_eq!(read(&store, seq), kept.then_some(seq), "{way}: event {seq}, after it");
        }
        drop(store);
        let _ = std::fs::remove_dir_all(&base);
    }
}

// --- The cost of opening --------------------------------------------------------------------------------------------

// The bytes of a record of the chain, as the spec's table says them, and its link.
fn chain_of(count: u64) -> (Vec<u8>, [u8; 32]) {
    let mut out = b"SKA1".to_vec();
    let mut before = [0u8; 32];
    for first in 1..=count {
        let mut head = vec![1u8, 0, 0, 0, 0, 0, 0, 0];
        for value in [first, 1, first, first] {
            head.extend_from_slice(&value.to_le_bytes());
        }
        let time = i64::try_from(first).expect("a frame number") * 1000;
        for value in [time, time] {
            head.extend_from_slice(&value.to_le_bytes());
        }
        for value in [1u64, 1, 100] {
            head.extend_from_slice(&value.to_le_bytes());
        }
        head.extend_from_slice(&[7u8; 32]);
        let mut hash = Sha256::new();
        hash.update(before);
        hash.update(&head);
        before = hash.finish();
        out.extend_from_slice(&head);
        out.extend_from_slice(&before);
    }
    (out, before)
}

// A store whose archive holds `count` segments of one frame each, and whose `segments/` begins after them, with a
// checkpoint at the last archived frame: as a log of years opens.
fn long_store(path: &Path, count: u64) {
    let (chain, link) = chain_of(count);
    let mut store = Store::create(path, &root()).expect("created");
    let anchor = record(vec![
        ("records", Value::Int(i64::try_from(count).expect("a count"))),
        ("link", Value::text(hex(&link).as_str())),
    ]);
    store
        .write_root(&record(vec![("k", Value::text("skelpy-log")), ("format", Value::Int(5)), ("archive", anchor)]))
        .expect("the root");
    drop(store);
    std::fs::create_dir(path.join("archive")).expect("the archive");
    std::fs::write(path.join("archive").join("chain"), &chain).expect("the chain");
    let next = count + 1;
    std::fs::remove_file(path.join("segments").join(format!("{:016}.seg", 1))).expect("removed");
    let mut seg = b"SKS1".to_vec();
    seg.extend_from_slice(&next.to_le_bytes());
    std::fs::write(path.join("segments").join(format!("{next:016}.seg")), &seg).expect("the segment");
    let mut ckp = b"SKC1".to_vec();
    ckp.extend_from_slice(&count.to_le_bytes());
    ckp.extend_from_slice(&count.to_le_bytes());
    frame_into(&record(vec![("time", Value::Int(1))]), None, Framed::Beside, &mut ckp).expect("framed");
    std::fs::write(path.join("checkpoints").join(format!("{count:016}.ckp")), &ckp).expect("the checkpoint");
}

fn time_open(path: &Path) -> f64 {
    let started = Instant::now();
    let (store, opened) = Store::open(path, Reading::FromCheckpoint).expect("opens");
    let checkpoint = opened.checkpoint.expect("a checkpoint");
    // What the world asks of the archive as it opens: whether events after its checkpoint were removed.
    let archive = store.archive().expect("an archive");
    assert!(!archive.removed_after(checkpoint.seq));
    let _ = store.archived_until();
    started.elapsed().as_secs_f64()
}

// A server opens from its checkpoint and reads none of the archive's segments, and of the chain only the record its
// root seals and those after it: opening a log of 4 000 archived segments and one of 16 000 costs about the same.
#[test]
fn opening_a_log_does_not_grow_with_its_archive() {
    let base = folder("open-cost");
    let small = base.join("small.sky.log");
    let large = base.join("large.sky.log");
    long_store(&small, 4_000);
    long_store(&large, 16_000);
    // The best of several opens of each, one after the other, so what the machine does meanwhile does not count.
    let (mut a, mut b) = (f64::INFINITY, f64::INFINITY);
    for tried in 0..60 {
        (a, b) = (a.min(time_open(&small)), b.min(time_open(&large)));
        if tried >= 6 && b < a * 2.0 {
            break;
        }
    }
    eprintln!("open with 4000 archived segments: {:.0} µs; with 16000: {:.0} µs; ratio {:.1}", a * 1e6, b * 1e6, b / a);
    assert!(b < a * 2.0, "opening grows with the archive: {a:.4}s for 4000 segments, {b:.4}s for 16000");
    let _ = std::fs::remove_dir_all(&base);
}

// `Archive::segments` alone, which `removed_after`, `archived_until`, `remove_old`, `event` and `events_until` each call,
// is quadratic in the records: 4x the records, about 16x the time.
#[test]
fn the_segments_of_the_archive_are_listed_in_linear_time() {
    let base = folder("segments-cost");
    let small = base.join("small.sky.log");
    let large = base.join("large.sky.log");
    long_store(&small, 4_000);
    long_store(&large, 16_000);
    let read = |path: &Path| Archive::read(path).expect("reads").expect("an archive");
    let (a, b) = (read(&small), read(&large));
    let time = |archive: &Archive, passes: u32| {
        let started = Instant::now();
        for _ in 0..passes {
            assert!(!archive.segments().is_empty());
        }
        started.elapsed().as_secs_f64()
    };
    // One pass is shorter than what the clock of some systems tells apart, so as many are timed as take a millisecond.
    let passes = (0..32).map(|power| 1 << power).find(|passes| time(&a, *passes) >= 0.001).expect("a pass takes time");
    // The best of several, so what the machine does meanwhile does not count.
    let best = |archive: &Archive| (0..5).map(|_| time(archive, passes)).fold(f64::INFINITY, f64::min);
    let (ta, tb) = (best(&a), best(&b));
    eprintln!("{passes} segments(): 4000 records {ta:.4}s; 16000 records {tb:.4}s; ratio {:.1}", tb / ta);
    assert!(tb < ta * 8.0, "4x the records took {:.1}x the time", tb / ta);
    let _ = std::fs::remove_dir_all(&base);
}

// --- A copy made while a server writes ------------------------------------------------------------------------------

// `copy_dir` lists the archive and then `segments/`: a segment moved into the archive between the two is in neither,
// and the copy has a gap ("begins at frame N, and frame M was next"). A writer archives as fast as it can while copies
// are made, and each copy is opened.
#[test]
fn a_copy_made_while_the_log_is_archived_opens() {
    let base = folder("copy-race");
    let path = base.join("app.sky.log");
    let mut writer = store(&path, 20, true);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stopping = stop.clone();
    let handle = std::thread::spawn(move || {
        let mut seq = 20;
        while !stopping.load(std::sync::atomic::Ordering::Relaxed) {
            seq += 1;
            writer.append(&[event(seq)]).expect("appended");
            if seq % 10 == 0 {
                writer.sync().expect("synced");
                let n = writer.next() - 1;
                let value = record(vec![("time", Value::Int(1))]);
                writer.checkpoint(&Checkpoint { n, seq, value }).expect("a checkpoint");
                writer.archive_old(false).expect("archived");
            }
        }
    });
    let mut failures = Vec::new();
    let started = Instant::now();
    let mut copies = 0;
    while started.elapsed().as_secs() < 4 && failures.len() < 3 {
        copies += 1;
        let to = base.join(format!("copy-{copies}"));
        match copy_dir(&path, &to) {
            Err(err) => failures.push(format!("copy {copies}: {err}")),
            Ok(()) => {
                if let Err(err) = Store::open(&to, Reading::FromCheckpoint) {
                    failures.push(format!("copy {copies} does not open: {err}"));
                }
            }
        }
        let _ = std::fs::remove_dir_all(&to);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    handle.join().expect("the writer");
    eprintln!("{copies} copies, {} failed", failures.len());
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    let _ = std::fs::remove_dir_all(&base);
}

// --- The seal ---------------------------------------------------------------------------------------------------------

// `Archive::remove` writes a segment again from the bytes on disk without holding them to the hash of its last record:
// a segment changed in the archive (an event taken out, its frames whole) is sealed as it is by the next removal, and
// `check --log` no longer tells it. It must refuse, as `check_files` would.
#[test]
fn a_removal_does_not_seal_a_segment_changed_in_the_archive() {
    use skelpy_core::log::frame::{Found, read_frame};
    let base = folder("launder");
    let path = base.join("app.sky.log");
    drop(store(&path, 200, true));
    let (mut store, _) = Store::open(&path, Reading::FromCheckpoint).expect("opens");
    let first = store.archive().expect("an archive").segments()[0].first;
    let seg = path.join("archive").join(format!("{first:016}.seg"));
    let bytes = std::fs::read(&seg).expect("the segment");
    // The segment without its first frame, every other frame whole.
    let Found::Frame(_, next) = read_frame(&bytes, 12, None) else { panic!("a frame") };
    let mut changed = bytes[..12].to_vec();
    changed.extend_from_slice(&bytes[next..]);
    std::fs::write(&seg, &changed).expect("changed");
    assert!(store.archive().expect("an archive").check_files().is_err(), "the change is told before");
    let removed = store.remove_old(i64::MAX, None, &mut |frame| seq_of(frame) % 2 == 1);
    let told = store.archive().expect("an archive").check_files().is_err();
    assert!(
        removed.is_err() || told,
        "the changed segment was sealed by the removal, and the change is no longer told"
    );
    let _ = std::fs::remove_dir_all(&base);
}

// A segment of the archive cut to fewer than its 12 bytes of head (damage on the disk) makes `Archive::remove` panic
// on `bytes[..12]`, in the server's turn, instead of saying the damage.
#[test]
fn a_segment_of_the_archive_cut_short_is_damage_not_a_panic() {
    let base = folder("short");
    let path = base.join("app.sky.log");
    drop(store(&path, 200, true));
    let (mut store, _) = Store::open(&path, Reading::FromCheckpoint).expect("opens");
    let first = store.archive().expect("an archive").segments()[0].first;
    std::fs::write(path.join("archive").join(format!("{first:016}.seg")), b"SKS1").expect("cut");
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        store.remove_old(i64::MAX, None, &mut |_| true).is_err()
    }));
    assert!(matches!(outcome, Ok(true)), "a cut segment panicked or was not told: {outcome:?}");
    let _ = std::fs::remove_dir_all(&base);
}

// A segment of only its head moved into the archive before its record holds no frame, and is told as damage: sealing
// it would never move the archive's end past it.
#[test]
fn a_segment_of_no_frames_moved_into_the_archive_is_damage_and_not_sealed_forever() {
    let base = folder("no-frames");
    let path = base.join("app.sky.log");
    drop(store(&path, 200, true));
    let end = Archive::read(&path).expect("reads").expect("an archive").end();
    let mut head = b"SKS1".to_vec();
    head.extend_from_slice(&end.to_le_bytes());
    std::fs::write(path.join("archive").join(format!("{end:016}.seg")), &head).expect("written");
    let opened = Store::open(&path, Reading::FromCheckpoint);
    assert!(matches!(opened, Err(skelpy_runtime::log::store::Trouble::Damage(_))));
    let _ = std::fs::remove_dir_all(&base);
}

// A root of the format of a log with an archive that says no archive is refused; one of format 4 without one is a root
// written before its store had an archive, and one of format 6 says that there is none.
#[test]
fn a_root_of_a_format_that_says_its_archive_is_refused_without_it() {
    let base = folder("format-5");
    let path = base.join("app.sky.log");
    let mut store = store(&path, 200, true);
    for format in [5, 6] {
        store
            .write_root(&record(vec![("k", Value::text("skelpy-log")), ("format", Value::Int(format))]))
            .expect("the root");
        assert!(Store::open(&path, Reading::Look).is_err(), "{format}");
    }
    drop(store);
    assert!(Store::open(&path, Reading::FromCheckpoint).is_err());
    let _ = std::fs::remove_dir_all(&base);
}

// --- The slow work of a store, off the thread that holds it (docs/design/disk.md) -----------------------------------

// An event a finder finds: who called it, and the name it wrote.
fn called(seq: u64) -> Value {
    let n = i64::try_from(seq).expect("a seq");
    record(vec![
        ("seq", Value::Int(n)),
        ("name", Value::text("bump")),
        ("time", Value::Int(n * 1000)),
        ("caller", Value::text(format!("caller-{}", seq % 7).as_str())),
        ("writes", record(vec![("count", record(vec![("value", Value::Int(n))]))])),
    ])
}

// The files of a folder, each by its name and what it holds.
fn held(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .expect("the folder")
        .flatten()
        .map(|entry| (entry.file_name().to_string_lossy().into_owned(), std::fs::read(entry.path()).expect("read")))
        .collect();
    out.sort();
    out
}

// A store of 200 events written as a server writes one, a checkpoint each ten events and its old segments archived
// after each. When `off`, what is beside each full segment is written by another thread than the one that appends,
// and the segments are made ready for the archive by another too; how many were.
fn served(path: &Path, off: bool) -> (Store, usize) {
    let mut store = Store::create(path, &root()).expect("created").with_segment_bytes(300);
    if off {
        store.write_beside_off();
    }
    let mut made = 0;
    for seq in 1..=200 {
        store.append(&[called(seq)]).expect("appended");
        if seq % 10 != 0 {
            continue;
        }
        store.sync().expect("synced");
        let n = store.next() - 1;
        let value = record(vec![("time", Value::Int(i64::try_from(seq * 1000).expect("a time")))]);
        store.checkpoint(&Checkpoint { n, seq, value }).expect("a checkpoint");
        let ready = if off {
            let (dir, full) = (store.dir().to_path_buf(), store.full_segments());
            std::thread::spawn(move || ready_segments(&dir, &full, None)).join().expect("made ready")
        } else {
            Vec::new()
        };
        made += ready.len();
        store.archive_segments(None, ready).expect("archived");
        // An event of a segment that has just become full is read at once, whoever writes its index.
        for back in 0..10 {
            assert_eq!(store.event(seq - back).expect("read").as_ref().map(seq_of), Some(seq - back));
        }
    }
    store.sync().expect("synced");
    (store, made)
}

#[test]
fn a_store_whose_slow_work_is_done_off_its_thread_holds_the_files_of_one_that_does_it_itself() {
    let base = folder("off-thread");
    let (waited, off) = (base.join("waited.sky.log"), base.join("off.sky.log"));
    for (path, is_off) in [(&waited, false), (&off, true)] {
        let (store, made) = served(path, is_off);
        assert_eq!(made > 0, is_off, "segments made ready by another thread");
        // What a caller's events are found by is there for each segment, archived or full, and for the last.
        let found = store.found(&[find::caller(&Value::text("caller-3").key())], 200).expect("found");
        let want: Vec<u64> = (1..=200).filter(|seq| seq % 7 == 3).collect();
        assert_eq!(found.iter().map(seq_of).collect::<Vec<_>>(), want, "off its thread: {is_off}");
        drop(store);
    }
    for dir in ["segments", "archive", "checkpoints"] {
        let (one, other) = (held(&waited.join(dir)), held(&off.join(dir)));
        assert!(!one.is_empty(), "{dir} holds nothing");
        let names = |held: &[(String, Vec<u8>)]| held.iter().map(|(name, _)| name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&one), names(&other), "the files of {dir}");
        for ((name, bytes), (_, others)) in one.iter().zip(&other) {
            assert!(bytes == others, "{dir}/{name} is not the same written off the thread");
        }
    }
    let (store, opened) = Store::open(&off, Reading::FromCheckpoint).expect("it opens");
    assert_eq!(opened.last_seq(), 200);
    assert_eq!(store.events_until(200).expect("read").len(), 200);
    let _ = std::fs::remove_dir_all(&base);
}

// What a thread writes beside a segment that became full is waited for by what reads or moves that segment, and by
// nothing else of the store: the full segments are said, and another segment is moved into the archive, while it
// writes. The thread is held here where it begins the index: a pipe is in the place of the file it writes it to,
// which takes nothing until something reads it. A store that waited for the thread would wait until the watch below
// let it go, and that is what the test would say. On Linux, where a pipe is never taken for a file made durable.
#[cfg(target_os = "linux")]
#[test]
fn what_is_written_beside_a_full_segment_is_waited_for_only_by_what_reads_that_segment() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let base = folder("beside-held");
    let path = base.join("app.sky.log");
    let segments = path.join("segments");
    let mut store = Store::create(&path, &root()).expect("created").with_segment_bytes(300);
    store.write_beside_off();
    // Events appended until the store holds this many segments: the last of them, which is the first of the newest.
    let mut seq = 0;
    let mut grow = |store: &mut Store, until: usize| {
        while files(&segments, "seg").len() < until {
            seq += 1;
            store.append(&[called(seq)]).expect("appended");
            store.sync().expect("synced");
        }
        seq
    };
    // Two segments, and a checkpoint of the first event of the second: the first segment is the archive's to take.
    let in_second = grow(&mut store, 2);
    let n = store.next() - 1;
    let value = record(vec![("time", Value::Int(1000))]);
    store.checkpoint(&Checkpoint { n, seq: in_second, value }).expect("a checkpoint");
    let second = files(&segments, "seg")[1].clone();
    let pipe = PathBuf::from(format!("{}.tmp", second.with_extension("idx").display()));
    assert!(std::process::Command::new("mkfifo").arg(&pipe).status().expect("mkfifo runs").success());
    // The second becomes full, and the thread that writes what is beside it is held at the pipe.
    grow(&mut store, 3);
    // The watch: a thread held longer than a store ever takes for what follows is let go, and that is known. It is
    // let go too when the test ends before it says it is done, so the store is not left waiting for it.
    let (done, wait) = std::sync::mpsc::channel::<()>();
    let let_go = std::sync::Arc::new(AtomicBool::new(false));
    let watch = std::thread::spawn({
        let (pipe, let_go) = (pipe.clone(), std::sync::Arc::clone(&let_go));
        move || {
            if wait.recv_timeout(std::time::Duration::from_secs(10)).is_err() {
                let_go.store(true, Ordering::SeqCst);
                drop(std::fs::File::open(&pipe));
            }
        }
    });
    let full = store.full_segments().len();
    let archived = store.archive_segments(None, Vec::new()).expect("archived");
    let beside = second.with_extension("idx").exists();
    done.send(()).expect("the watch waits");
    watch.join().expect("the watch");
    assert!(!let_go.load(Ordering::SeqCst), "the store waited for what a thread writes beside another segment");
    assert_eq!((full, archived, beside), (2, true, false));
    assert_eq!(files(&path.join("archive"), "seg").len(), 1);
    // The pipe read lets the thread go: it gave the index to the pipe, which is no file to make durable, and wrote
    // nothing more. What reads the second segment waits for the thread to be done, and makes from the segment the
    // index that is not there.
    let given = std::fs::read(&pipe).expect("the pipe");
    assert!(!given.is_empty());
    std::fs::remove_file(&pipe).expect("the pipe goes");
    assert_eq!(store.event(in_second).expect("it reads").as_ref().map(seq_of), Some(in_second));
    assert!(second.with_extension("idx").exists());
    drop(store);
    Store::open(&path, Reading::FromCheckpoint).expect("it opens");
    let _ = std::fs::remove_dir_all(&base);
}
