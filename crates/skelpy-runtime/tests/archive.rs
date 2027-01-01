//! The archive of a store (docs/spec/log.md, "The archive"): a log that grows past its checkpoints moves its old
//! segments into `archive/`, each sealed in a chain the root anchors; what changes the archive or cuts its chain is
//! told, and what a stop left half done is finished when the log opens. A forget leaves the archive, the segments, and
//! the checkpoints as they are, and only deletes the person's key. A program that keeps its log for a time removes the old events that hold nothing of a
//! person's, keeps a checkpoint in the archive to open from, and refuses an instant whose events are gone.

use skelpy_core::check::program::Program;
use skelpy_core::log::event::Event;
use skelpy_core::value::Value;
use skelpy_runtime::disk::{refuse, steps};
use skelpy_runtime::log::archive::{Archive, Record};
use skelpy_runtime::log::room::MADE_AHEAD;
use skelpy_runtime::log::store::{Reading, Store};
use skelpy_runtime::world::{Ids, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PROGRAM: &str = "record Note {
  id: Id
  personal body of id: Text
}

shared notes: List[Note] = []
shared count = 0

effect keep(personal body of caller: Text) {
  allow anyone
  notes[caller] <- Note { id: caller, body: body }
}

effect bump() {
  allow anyone
  count <- count + 1
}

effect forget_me() {
  allow anyone
  forget caller
}
";

const DAY: i64 = 86_400_000;

// How many changes of the disk a forget makes: its event written and made durable, as any commit's is, and its
// person's key written over and that made durable.
const FORGET_CHANGES: u64 = 4;

fn resolved(text: &str) -> Result<Program, String> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.map_err(|why| format!("{why:?}"))
}

fn compiled(text: &str) -> Arc<Program> {
    Arc::new(resolved(text).expect("it compiles"))
}

// The same program, keeping its log thirty days.
fn kept_program() -> Arc<Program> {
    compiled(&format!("{PROGRAM}\nlog keep 30.days\n"))
}

// A folder of its own for a test, empty.
fn folder(what: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-archive-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

// A world on its log, with small segments and frequent checkpoints, so the archive is reached soon.
fn opened(prog: &Arc<Program>, path: &Path) -> World {
    let mut world = World::open(prog, path, Ids::Seeded(5)).expect("the log opens");
    world.logs.echo = false;
    world.segment_bytes(2000);
    world.checkpoint_every(20);
    world
}

fn bump(world: &mut World, times: usize) {
    for _ in 0..times {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
}

fn records(path: &Path) -> Vec<Record> {
    Archive::read(path).expect("the chain reads").map(|archive| archive.records().to_vec()).unwrap_or_default()
}

// The root's format and how many records of the archive it counts.
fn anchor(path: &Path) -> (i64, i64) {
    let root = skelpy_runtime::log::store::read_root(path).expect("the root reads");
    let int = |value: Option<&Value>| match value {
        Some(Value::Int(n)) => *n,
        other => panic!("not a number: {other:?}"),
    };
    let records = root.field("archive").expect("the root anchors the archive").field("records");
    (int(root.field("format")), int(records))
}

fn seqs(world: &World) -> Vec<i64> {
    world.history().expect("the history reads").iter().map(|event| event.seq).collect()
}

fn shown(world: &World, name: &str) -> Option<String> {
    world.read(name).map(Value::show)
}

fn count(world: &World) -> Option<Value> {
    world.read("count").cloned()
}

fn segment(path: &Path, first: u64) -> PathBuf {
    path.join("archive").join(format!("{first:016}.seg"))
}

fn subjects(path: &Path) -> Vec<String> {
    let keys = skelpy_runtime::log::keyfile::KeyFile::open(&path.join("keys")).expect("the keys");
    keys.keys().subjects().into_iter().map(str::to_string).collect()
}

fn files_in(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("the folder")
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|found| found == ext))
        .collect();
    out.sort();
    out
}

// A log with a person's note at the start and then ten bumps a day for 45 days, kept thirty days: what each bump left
// the count at, and when.
fn kept_log(base: &Path) -> (Arc<Program>, PathBuf, Value, Vec<(i64, i64)>) {
    let prog = kept_program();
    let path = base.join("app.sky.log");
    let mut world = opened(&prog, &path);
    let anna = world.session("anna", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
    let mut counts = Vec::new();
    for _ in 0..45 {
        world.advance(DAY).expect("the clock moves");
        for _ in 0..10 {
            bump(&mut world, 1);
            let time = world.log().last().expect("the bump").time;
            counts.push((time, i64::try_from(counts.len()).expect("a count") + 1));
        }
    }
    drop(world);
    (prog, path, anna, counts)
}

#[test]
fn a_log_that_grows_past_its_checkpoints_moves_its_old_segments_into_the_archive() {
    let base = folder("grows");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    world.session("anna", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
    bump(&mut world, 200);
    let held = records(&path);
    assert!(!held.is_empty(), "segments were archived");
    assert!(held.iter().all(|record| record.kind == 1));
    assert!(path.join("archive").join("chain").is_file());
    assert_eq!(anchor(&path), (6, i64::try_from(held.len()).expect("a count")), "the root is of format 6 and seals it");
    let want = (shown(&world, "count"), shown(&world, "notes"), seqs(&world));
    assert_eq!(want.2, (1..=201).collect::<Vec<_>>());
    drop(world);
    // Opened again, it is the world it was, and looked at, it holds every event.
    let mut again = opened(&prog, &path);
    assert_eq!((shown(&again, "count"), shown(&again, "notes")), (want.0.clone(), want.1.clone()));
    let looked = World::reading(&prog, &path).expect("it reads");
    assert_eq!(seqs(&looked), want.2);
    assert_eq!(shown(&looked, "count"), want.0);
    // It goes on archiving.
    bump(&mut again, 200);
    let later = records(&path);
    assert!(later.len() > held.len(), "{} records, and {} before", later.len(), held.len());
    assert_eq!(later[..held.len()], held[..], "the records before are kept as they were");
    assert_eq!(anchor(&path).1, i64::try_from(later.len()).expect("a count"));
    drop(again);
    World::reading(&prog, &path).expect("it reads");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_segment_or_a_record_of_the_archive_changed_or_a_chain_cut_back_is_told() {
    let base = folder("sealed");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    bump(&mut world, 200);
    drop(world);
    let first = records(&path)[0].first;
    let seg = segment(&path, first);
    // One byte of a frame of an archived segment.
    let bytes = std::fs::read(&seg).expect("the segment");
    let mut changed = bytes.clone();
    changed[20] ^= 1;
    std::fs::write(&seg, &changed).expect("written");
    let why = World::reading(&prog, &path).err().expect("refused").join("\n");
    assert!(why.contains(&format!("{first:016}.seg")), "{why}");
    std::fs::write(&seg, &bytes).expect("put back");
    World::reading(&prog, &path).expect("it reads again");
    // The chain cut back by one record the root counts.
    let chain = path.join("archive").join("chain");
    let held = std::fs::read(&chain).expect("the chain");
    std::fs::write(&chain, &held[..held.len() - 144]).expect("cut");
    let why = World::open(&prog, &path, Ids::Seeded(5)).err().expect("refused").join("\n");
    assert!(why.contains("the root counts"), "{why}");
    let why = World::reading(&prog, &path).err().expect("refused").join("\n");
    assert!(why.contains("the root counts"), "{why}");
    // A record changed: its hash. A server reads only the end of the chain as it opens, and the rest, its links
    // checked, the first time it asks of a segment: before it reads or removes anything of the archive.
    let mut changed = held.clone();
    changed[4 + 80] ^= 1;
    std::fs::write(&chain, &changed).expect("written");
    let world = World::open(&prog, &path, Ids::Seeded(5)).expect("a server opens from the end of the chain");
    let why = world.history().expect_err("refused as the archive is read");
    assert!(why.contains("does not follow"), "{why}");
    drop(world);
    let why = World::reading(&prog, &path).err().expect("refused").join("\n");
    assert!(why.contains("does not follow"), "{why}");
    std::fs::write(&chain, &held).expect("put back");
    let again = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
    assert_eq!(count(&again), Some(Value::Int(200)));
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn what_a_stop_left_half_done_in_the_archive_is_finished_when_the_log_opens() {
    let base = folder("stop");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    bump(&mut world, 200);
    drop(world);
    let archive = path.join("archive");
    let chain = archive.join("chain");
    // A record cut short at the end of the chain is cut away.
    let held = records(&path).len();
    let mut bytes = std::fs::read(&chain).expect("the chain");
    bytes.extend_from_slice(&[7; 10]);
    std::fs::write(&chain, &bytes).expect("written");
    let mut world = opened(&prog, &path);
    assert_eq!(std::fs::metadata(&chain).expect("the chain").len(), 4 + 144 * held as u64);
    bump(&mut world, 1);
    drop(world);
    // A segment moved into the archive before its record was written is sealed, and the root counts it.
    let held = records(&path).len();
    let segments = files_in(&path.join("segments"), "seg");
    assert!(segments.len() >= 2, "a full segment and the last");
    let moved = segments[0].clone();
    let name = moved.file_name().expect("a name").to_owned();
    std::fs::rename(&moved, archive.join(&name)).expect("moved");
    let idx = moved.with_extension("idx");
    if idx.exists() {
        std::fs::rename(&idx, archive.join(&name).with_extension("idx")).expect("moved");
    }
    let world = opened(&prog, &path);
    assert_eq!(count(&world), Some(Value::Int(201)));
    drop(world);
    let now = records(&path);
    assert_eq!(now.len(), held + 1);
    assert_eq!(format!("{:016}.seg", now[held].first), name.to_string_lossy());
    assert_eq!(anchor(&path).1, i64::try_from(held + 1).expect("a count"));
    let looked = World::reading(&prog, &path).expect("it reads");
    assert_eq!(seqs(&looked), (1..=201).collect::<Vec<_>>());
    // What is beside a segment that no record seals is taken away.
    let pending = archive.join("pending");
    std::fs::create_dir_all(&pending).expect("a folder");
    let beside = pending.join(format!("{:016}.seg", now[0].first));
    std::fs::write(&beside, b"SKS1 half written").expect("written");
    let stray = pending.join(format!("{:016}.idx", 999_999));
    std::fs::write(&stray, b"SKS1 half written").expect("written");
    let world = opened(&prog, &path);
    assert!(!beside.exists(), "what no record seals is taken away");
    assert!(!stray.exists(), "a file half written with no record is taken away too");
    drop(world);
    World::reading(&prog, &path).expect("it reads");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_forget_leaves_the_archive_as_it_is_and_the_person_s_values_there_read_as_forgotten() {
    let base = folder("forget");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    let anna = world.session("anna", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
    let seq = world.seq();
    bump(&mut world, 200);
    let held = records(&path);
    let record = held
        .iter()
        .find(|record| (record.first_seq..=record.last_seq).contains(&u64::try_from(seq).expect("a number")))
        .expect("the note's event is archived")
        .clone();
    let chain = path.join("archive").join("chain");
    let chain_before = std::fs::read(&chain).expect("the chain");
    let seg_before = std::fs::read(segment(&path, record.first)).expect("its segment");
    assert!(world.call("forget_me", "anna", Vec::new(), None).ok());
    bump(&mut world, 100);
    drop(world);
    // The chain holds as it was, with what was archived since after it, and the segment is the same bytes.
    let chain_after = std::fs::read(&chain).expect("the chain");
    assert!(chain_after.starts_with(&chain_before), "the chain is only appended to");
    assert_eq!(std::fs::read(segment(&path, record.first)).expect("its segment"), seg_before);
    assert!(!subjects(&path).contains(&anna.key()), "anna's key is deleted");
    let looked = World::reading(&prog, &path).expect("it reads, its archive sealed");
    assert!(looked.root().forgotten.contains(&anna.key()));
    let history = looked.history().expect("the history");
    let event = history.iter().find(|event| event.seq == seq).expect("the note's event");
    assert_eq!(event.name, "keep");
    assert_eq!(event.args.items().first(), Some(&Value::Forgotten), "{}", event.args.show());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_log_kept_thirty_days_removes_the_old_events_that_hold_nothing_of_a_person_s() {
    let base = folder("keep");
    let (prog, path, anna, counts) = kept_log(&base);
    assert!(records(&path).iter().any(|record| record.kind == 2), "events were removed");
    let total = i64::try_from(counts.len()).expect("a count");
    let looked = World::reading(&prog, &path).expect("it reads");
    assert_eq!(count(&looked), Some(Value::Int(total)));
    let history = looked.history().expect("the history");
    let bumps = history.iter().filter(|event| event.name == "bump").count();
    assert!(bumps < counts.len(), "{bumps} bumps of {} are kept", counts.len());
    assert!(history.iter().any(|event| event.name == "keep"), "the event with anna's note is kept");
    // The state at an instant after the last removal is worked out from a checkpoint; before it, refused.
    let mut rewound = World::reading(&prog, &path).expect("it reads");
    let (time, at) = counts[counts.len() - 15];
    rewound.rewind(time).expect("a recent instant");
    assert_eq!(count(&rewound), Some(Value::Int(at)));
    let (time, _) = counts[5];
    let why = rewound.rewind(time).expect_err("an instant whose events were removed");
    assert!(why.contains("no longer holds every event"), "{why}");
    // Opened again, as a server restarts, it is the world it was; and once anna is forgotten, her note's event, which
    // holds nothing that opens any more, is removed too.
    let mut world = opened(&prog, &path);
    assert_eq!(count(&world), Some(Value::Int(total)));
    let note = world.history().expect("the history").iter().find(|event| event.name == "keep").map(|event| event.seq);
    let note = note.expect("the note's event");
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
    world.advance(DAY).expect("the clock moves");
    bump(&mut world, 30);
    assert!(!world.history().expect("the history").iter().any(|event| event.seq == note), "the note's event is gone");
    drop(world);
    let looked = World::reading(&prog, &path).expect("it reads");
    assert!(!looked.history().expect("the history").iter().any(|event| event.seq == note));
    assert_eq!(count(&looked), Some(Value::Int(total + 30)));
    let again = opened(&prog, &path);
    assert_eq!(count(&again), Some(Value::Int(total + 30)));
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_log_whose_events_were_removed_opens_from_the_archive_s_checkpoint_and_without_one_is_refused() {
    let base = folder("checkpoint");
    let (prog, path, _, counts) = kept_log(&base);
    let total = i64::try_from(counts.len()).expect("a count");
    assert!(!files_in(&path.join("archive"), "ckp").is_empty(), "the archive keeps a checkpoint");
    for file in files_in(&path.join("checkpoints"), "ckp") {
        std::fs::remove_file(file).expect("removed");
    }
    let world = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens from the archive's checkpoint");
    assert_eq!(count(&world), Some(Value::Int(total)));
    drop(world);
    for file in files_in(&path.join("archive"), "ckp") {
        std::fs::remove_file(file).expect("removed");
    }
    let why = World::open(&prog, &path, Ids::Seeded(5)).err().expect("refused").join("\n");
    assert!(why.contains("put back a copy with the command restore"), "{why}");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_copy_holds_the_archive_and_a_restore_puts_it_back() {
    let base = folder("copy");
    let path = base.join("app.sky.log");
    let copy = base.join("copy.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    bump(&mut world, 200);
    world.copy_log(copy.to_str().expect("a path")).expect("copied");
    drop(world);
    assert!(copy.join("archive").join("chain").is_file());
    let looked = World::reading(&prog, &copy).expect("the copy reads, its archive sealed");
    assert_eq!(seqs(&looked), (1..=200).collect::<Vec<_>>());
    // The log loses its archive, and the copy puts it back.
    std::fs::remove_dir_all(path.join("archive")).expect("removed");
    assert!(World::open(&prog, &path, Ids::Seeded(5)).is_err(), "a root that seals an archive that is not there");
    skelpy_runtime::log::restore::restore(&path, &copy, skelpy_runtime::log::restore::Keep::Lacked).expect("restored");
    assert!(path.join("archive").join("chain").is_file());
    let looked = World::reading(&prog, &path).expect("it reads");
    assert_eq!(seqs(&looked), (1..=200).collect::<Vec<_>>());
    let world = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
    assert_eq!(count(&world), Some(Value::Int(200)));
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

// A copy made each night to one place: each takes the place of the one before, which it holds whole. One of a log that
// was begun again does not: the copy that was there is all there is of the other.
#[test]
fn a_copy_takes_the_place_of_one_it_holds_whole_and_keeps_any_other_beside_it() {
    let base = folder("copies");
    let path = base.join("app.sky.log");
    let copy = base.join("night");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    for _ in 0..2 {
        bump(&mut world, 3);
        assert_eq!(world.copy_log(copy.to_str().expect("a path")).expect("copied").replaced, None);
    }
    drop(world);
    std::fs::remove_dir_all(&path).expect("the log is gone");
    let mut world = opened(&prog, &path);
    bump(&mut world, 1);
    let copied = world.copy_log(copy.to_str().expect("a path")).expect("copied");
    let kept = copied.replaced.expect("the copy that was there is kept");
    assert_eq!((kept.path.clone(), kept.last), (base.join("night.replaced"), Some(6)));
    let read = |at: &std::path::Path| seqs(&World::reading(&prog, at).expect("it reads"));
    assert_eq!((read(&kept.path), read(&copy)), ((1..=6).collect(), vec![1]));
    let mut there: Vec<String> = std::fs::read_dir(&base)
        .expect("the folder")
        .map(|entry| entry.expect("an entry").file_name().to_string_lossy().into_owned())
        .collect();
    there.sort();
    assert_eq!(there, ["app.sky.log", "night", "night.replaced"]);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_log_is_kept_thirty_days_at_least() {
    let short = resolved(&format!("{PROGRAM}\nlog keep 1.day\n")).expect_err("refused");
    assert!(short.contains("thirty days at least"), "{short}");
    assert!(resolved(&format!("{PROGRAM}\nlog keep 30.days\n")).is_ok());
}

// A program that says twice how long its log is kept is told it says it once, not that a name is declared twice.
#[test]
fn a_program_that_says_twice_how_long_its_log_is_kept_is_told_it_says_it_once() {
    let twice = resolved(&format!("{PROGRAM}\nlog keep 30.days\nlog keep 1.year\n")).expect_err("refused");
    assert!(twice.contains("says once"), "{twice}");
}

// A full segment of `segments/` before the checkpoint a world opened from is passed over when the store opens, and its
// events are still read.
#[test]
fn a_world_opened_again_reads_the_events_of_the_segments_before_its_checkpoint() {
    let base = folder("history");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    bump(&mut world, 200);
    drop(world);
    let again = opened(&prog, &path);
    assert_eq!(seqs(&again), (1..=200).collect::<Vec<_>>());
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

// A forget after the log was opened again writes the segments before the checkpoint that hold the person's events again
// whole, and the log opens.
#[test]
fn a_forget_after_the_log_was_opened_again_keeps_the_segments_before_the_checkpoint() {
    let base = folder("reopened");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    let anna = world.session("anna", None);
    for n in 0..200 {
        assert!(world.call("keep", "anna", vec![Value::text(format!("note {n}").as_str())], None).ok());
    }
    drop(world);
    let mut world = opened(&prog, &path);
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna)).ok());
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(5)).expect("the log opens after the forget");
    assert_eq!(seqs(&again).len(), 201);
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

// Of a log kept for a time, a forget whose person's event is archived and still in the world's memory has it removed,
// though events were removed from its segment before.
#[test]
fn a_forget_of_an_archived_event_still_in_memory_has_it_removed_from_a_log_kept_for_a_time() {
    let base = folder("memory");
    let path = base.join("app.sky.log");
    let prog = kept_program();
    let mut world = opened(&prog, &path);
    let anna = world.session("anna", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
    let note = world.seq();
    for _ in 0..45 {
        world.advance(DAY).expect("the clock moves");
        bump(&mut world, 10);
    }
    assert!(world.log().iter().any(|event| event.seq == note), "the note's event is in memory");
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna)).ok());
    world.advance(DAY).expect("the clock moves");
    bump(&mut world, 30);
    drop(world);
    let looked = World::reading(&prog, &path).expect("it reads");
    assert!(!looked.history().expect("the history").iter().any(|event| event.seq == note), "the note's event is gone");
    let _ = std::fs::remove_dir_all(&base);
}

// A stop between a forget's keys and what it does to the archive of a log kept for a time: the event of the forget is
// in the log and its key is deleted, and the archived event that held the person's value, which now holds nothing
// that opens, is still there. The log opened again finds the forget among its events and looks at the archive again.
#[test]
fn a_forget_a_stop_cut_before_the_archive_has_its_old_events_removed_when_the_log_opens() {
    let base = folder("cut-forget");
    let (prog, path, anna, _) = kept_log(&base);
    let mut world = opened(&prog, &path);
    let note = world.history().expect("the history").iter().find(|event| event.name == "keep").map(|event| event.seq);
    let note = note.expect("the note's event");
    // The disk takes the forget's event and the key written over, and nothing after.
    refuse(Some(skelpy_runtime::disk::Refusal::From(FORGET_CHANGES + 1)));
    let _ = world.call("forget_me", "anna", Vec::new(), Some(anna.clone()));
    drop(world);
    refuse(None);
    assert!(!subjects(&path).contains(&anna.key()), "her key is deleted");
    let held = |world: &World| world.history().expect("the history").iter().any(|event| event.seq == note);
    let looked = World::reading(&prog, &path).expect("it reads");
    assert!(looked.forgotten(&anna) && held(&looked), "forgotten, and the event that held her note is there still");
    drop(looked);
    let again = opened(&prog, &path);
    assert!(again.forgotten(&anna) && !held(&again), "the log that opens has it removed");
    drop(again);
    assert!(!held(&World::reading(&prog, &path).expect("it reads")));
    let _ = std::fs::remove_dir_all(&base);
}

// What a folder of the log holds, each file with its bytes.
fn held(dir: &Path, ext: &str) -> Vec<(PathBuf, Vec<u8>)> {
    let bytes = |file: &PathBuf| std::fs::read(file).expect("the file reads");
    files_in(dir, ext).into_iter().map(|file| (bytes(&file), file)).map(|(bytes, file)| (file, bytes)).collect()
}

// The calls of `keep` in the history of a log whose note reads as forgotten: how many they are.
fn notes_forgotten(world: &World) -> usize {
    let history = world.history().expect("the history reads");
    let forgotten = |event: &&Event| event.name == "keep" && event.args.items().first() == Some(&Value::Forgotten);
    history.iter().filter(forgotten).count()
}

// A forget deletes its person's key and writes nothing of the log again: the checkpoints are those that were there,
// and each segment is as it was, the last with the frames of the forget after what it held. What they hold of the
// person is sealed with the key that went, so the log opens from a checkpoint of before the forget with the person
// forgotten in every event.
#[test]
fn a_forget_writes_nothing_of_the_log_again() {
    let base = folder("forget-writes-nothing");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    let anna = world.session("anna", None);
    for n in 0..200 {
        assert!(world.call("keep", "anna", vec![Value::text(format!("note {n}").as_str())], None).ok());
    }
    drop(world);
    let mut world = opened(&prog, &path);
    // No checkpoint is due at the forget, so what is there after it is what the forget left.
    world.checkpoint_every(1000);
    let (segments, checkpoints) = (held(&path.join("segments"), "seg"), held(&path.join("checkpoints"), "ckp"));
    assert!(segments.len() > 1 && !checkpoints.is_empty(), "{} segments", segments.len());
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
    drop(world);
    assert!(!subjects(&path).contains(&anna.key()), "anna's key is deleted");
    assert!(held(&path.join("checkpoints"), "ckp") == checkpoints, "the checkpoints are those of before the forget");
    let after = held(&path.join("segments"), "seg");
    for (file, bytes) in &segments {
        let now = after.iter().find(|(held, _)| held == file).map(|(_, bytes)| bytes);
        assert!(now.is_some_and(|now| now.starts_with(bytes)), "{} is written again", file.display());
    }
    let (_, read) = Store::open(&path, Reading::FromCheckpoint).expect("it opens");
    assert!(read.checkpoint.is_some_and(|checkpoint| checkpoint.seq < 201), "a checkpoint of before the forget");
    let again = World::open(&prog, &path, Ids::Seeded(5)).expect("it opens");
    assert_eq!((seqs(&again).len(), notes_forgotten(&again)), (201, 200));
    assert!(shown(&again, "notes").is_some_and(|notes| !notes.contains("note 199")), "the note is forgotten");
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

// The archive of a log kept for a time keeps a checkpoint a day at most, named by its frame and its time, so it is never
// read to learn when it was.
#[test]
fn the_archive_keeps_a_checkpoint_a_day_at_most_named_by_its_time() {
    let base = folder("spaced");
    let (_, path, _, counts) = kept_log(&base);
    let kept = files_in(&path.join("archive"), "ckp");
    assert!(kept.len() >= 2, "{} checkpoints in the archive", kept.len());
    let times: Vec<i64> = kept
        .iter()
        .map(|file| {
            let stem = file.file_stem().and_then(|stem| stem.to_str()).expect("a name");
            stem.split_once('.').and_then(|(_, time)| time.parse().ok()).expect("its time in its name")
        })
        .collect();
    assert!(times.windows(2).all(|pair| pair[1] - pair[0] >= DAY), "{times:?}");
    // Of those older than the thirty days the log is kept, the newest is kept, for the state at the first instant the
    // log still holds, and the ones before it are gone.
    let last = counts.last().expect("a bump").0;
    let old = times.iter().filter(|time| **time < last - 30 * DAY).count();
    assert_eq!(old, 1, "of {} checkpoints of the archive, those older than the log is kept", times.len());
    let _ = std::fs::remove_dir_all(&base);
}

// --- The slow work of a server's log, off the world's thread (docs/design/disk.md) ---------------------------------

// A world as a server holds it: the commits of a turn written together, and, when `off`, its checkpoints, the
// segments made ready for the archive, and what is beside a full segment, each by another thread than the world's.
fn served(prog: &Arc<Program>, path: &Path, off: bool) -> World {
    let mut world = opened(prog, path);
    world.hold_commits();
    if off {
        world.log_off_world();
    }
    world
}

// The end of a server's turn: what was committed in it is on disk.
fn turn(world: &mut World) {
    world.write_held().expect("the turn is written");
    world.hold_commits();
}

// A day of a shop's counter: a note of each of thirty callers, and bumps between them, seven a turn.
fn a_day(world: &mut World) {
    for round in 0..30 {
        let who = format!("caller-{round}");
        assert!(world.call("keep", &who, vec![Value::text(format!("a note of {who}").as_str())], None).ok());
        for at in 0..21 {
            assert!(world.call("bump", "bruno", Vec::new(), None).ok());
            if at % 7 == 6 {
                turn(world);
            }
        }
    }
    turn(world);
}

#[test]
fn a_log_whose_slow_work_is_off_the_world_s_thread_is_the_log_of_a_world_that_waits_for_it() {
    let base = folder("off-world");
    let prog = compiled(PROGRAM);
    let mut read = Vec::new();
    for off in [false, true] {
        let path = base.join(if off { "off.sky.log" } else { "waited.sky.log" });
        let mut world = served(&prog, &path, off);
        a_day(&mut world);
        // What the world holds of the day while its threads may still write is what it holds once they are done.
        let live = (count(&world), shown(&world, "notes"), seqs(&world));
        // A server's log keeps the room of its next segment made ahead, where room is made, and no other log does.
        // A log closed and opened by the world that holds it is the log of a server as it was: the room, taken away
        // meanwhile, is made again.
        let names = ["ahead", "ahead.tmp"].map(|name| path.join("segments").join(name));
        let lock = world.close_log().expect("the lock of the log");
        assert_eq!(names.iter().any(|name| name.exists()), off && MADE_AHEAD, "off the world's thread: {off}");
        for name in &names {
            let _ = std::fs::remove_file(name);
        }
        world.reopen_log(&path, lock).expect("the log opens again");
        drop(world);
        assert_eq!(names.iter().any(|name| name.exists()), off && MADE_AHEAD, "opened again, off: {off}");
        let again = World::open(&prog, &path, Ids::Seeded(5)).expect("the log opens");
        assert_eq!((count(&again), shown(&again, "notes"), seqs(&again)), live, "off the world's thread: {off}");
        drop(again);
        // The archive took the old segments, each with its index and its finder, and so has each full segment left.
        assert!(!records(&path).is_empty(), "nothing was archived, off the world's thread: {off}");
        for dir in ["archive", "segments"] {
            let mut segments = files_in(&path.join(dir), "seg");
            if dir == "segments" {
                segments.pop();
            }
            for one in segments {
                assert!(one.with_extension("idx").exists(), "no index beside {}", one.display());
                assert!(one.with_extension("find").exists(), "no finder beside {}", one.display());
            }
        }
        assert!(files_in(&path.join("checkpoints"), "ckp").len() <= 2);
        read.push(live);
    }
    assert_eq!(read[0], read[1], "the day read from one log and from the other");
    let _ = std::fs::remove_dir_all(&base);
}

// A state large enough for the thread that seals it and writes it to be at it still when the turn after begins: a
// note of each of six hundred callers, the first twelve of whom are given.
fn a_crowd(world: &mut World) -> Vec<Value> {
    let mut sessions = Vec::new();
    for round in 0..600 {
        let who = format!("caller-{round}");
        let session = world.session(&who, None);
        if round < 12 {
            sessions.push(session);
        }
        assert!(world.call("keep", &who, vec![Value::text(format!("a note of {who}").as_str())], None).ok());
        if round % 50 == 49 {
            turn(world);
        }
    }
    sessions
}

// A turn of enough commits, and of a log grown by more than the state takes, for a checkpoint to be due at its end,
// which starts the thread that writes it.
fn a_long_turn(world: &mut World, round: usize) {
    let long = "a long note, written again and again. ".repeat(640);
    bump(world, 25);
    for n in 0..8 {
        let note = format!("{round}.{n}: {long}");
        assert!(world.call("keep", "bruno", vec![Value::text(note.as_str())], None).ok());
    }
    turn(world);
}

// The frame the newest checkpoint of a log is of, and the last frame the log holds.
fn newest_checkpoint(path: &Path) -> (Option<u64>, u64) {
    let newest = files_in(&path.join("checkpoints"), "ckp").pop();
    let of = newest.and_then(|file| file.file_stem()?.to_str()?.parse().ok());
    let (store, _) = Store::open(path, Reading::Look).expect("the log reads");
    (of, store.next() - 1)
}

// A forget changes the disk as often whatever the log and the state hold, since it reads and writes nothing of them:
// its event is written and made durable, and its key is written over and that made durable. The event is what says
// the forget, so nothing else is written for it: the root names the person when a checkpoint next has it written.
#[test]
fn a_forget_changes_the_disk_as_often_whatever_the_log_holds() {
    let mut changes = Vec::new();
    for others in [2, 400] {
        let base = folder(&format!("forget-cost-{others}"));
        let path = base.join("app.sky.log");
        let prog = compiled(PROGRAM);
        let mut world = opened(&prog, &path);
        // One segment and no checkpoint, so nothing else is due at the forget.
        world.segment_bytes(64 << 20);
        world.checkpoint_every(100_000);
        let anna = world.session("anna", None);
        assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
        for n in 0..others {
            let who = format!("caller-{n}");
            assert!(world.call("keep", &who, vec![Value::text(format!("a note of {who}").as_str())], None).ok());
        }
        refuse(None);
        assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
        changes.push(steps());
        drop(world);
        assert!(!subjects(&path).contains(&anna.key()), "anna's key is deleted");
        let _ = std::fs::remove_dir_all(&base);
    }
    assert_eq!(changes, [FORGET_CHANGES, FORGET_CHANGES], "the changes of the disk of a forget");
}

// A checkpoint being written when a forget comes is of the state before it. The forget does not wait for it, and it
// is taken when it is there, as any other: what it holds of the person is sealed with the key that went. The log
// opens from the checkpoints written across the forgets as the world that wrote it, each person forgotten in it.
#[test]
fn a_forget_waits_for_no_checkpoint_a_thread_is_writing() {
    let base = folder("off-world-forget");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = served(&prog, &path, true);
    let sessions = a_crowd(&mut world);
    for (round, session) in sessions.into_iter().enumerate() {
        // The forget comes at once after the turn that starts the thread.
        a_long_turn(&mut world, round);
        let before = files_in(&path.join("checkpoints"), "ckp");
        let who = format!("caller-{round}");
        assert!(world.call("forget_me", &who, Vec::new(), Some(session)).ok(), "{who} is forgotten");
        turn(&mut world);
        let own = files_in(&path.join("checkpoints"), "ckp");
        assert!(before.iter().rev().take(1).all(|one| own.contains(one)), "the forget of {who} took a checkpoint away");
        bump(&mut world, 1);
        turn(&mut world);
    }
    let live = (count(&world), shown(&world, "notes"), seqs(&world));
    drop(world);
    assert_eq!(subjects(&path).len(), 600 - 12 + 1, "each person forgotten has no key");
    assert!(newest_checkpoint(&path).0.is_some(), "the log has a checkpoint to open from");
    let again = World::open(&prog, &path, Ids::Seeded(5)).expect("the log opens");
    assert_eq!((count(&again), shown(&again, "notes"), seqs(&again)), live);
    assert_eq!(notes_forgotten(&again), 12, "the note of each person forgotten reads as forgotten");
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

// The notes of many people, more than a turn goes through, in each segment the archive takes: a server's world lets go
// of where their values were there at the ends of its turns, some at each, and says something is due until they all
// are, so its turns follow one another; it is meanwhile the world that lets go of them at once, which never has any
// left. A person forgotten in the turn after the archive took a segment is forgotten in both, whether their note is
// one the archive took and the world went through, one it took and the world did not go through yet, or one it did
// not take; a world that closes its log and opens it again with some left goes on as the other; and each log opens
// as the world that wrote it. The first segment of a server's log gives way to one begun in room made ahead when it
// holds a sixty-fourth of a segment (`Store::make_room_ahead`): the archive takes it with its few notes, which the
// turn goes through whole, and the segments of many notes come after it.
#[test]
fn where_the_values_of_many_people_were_in_what_the_archive_took_is_let_go_of_over_the_turns_after() {
    let base = folder("off-world-marks");
    let prog = compiled(PROGRAM);
    let people = 3000;
    // What each world is at its end, and the turns after which a person was forgotten: those of the server's world,
    // which the world that waits is then given to follow.
    let (mut read, mut forgets): (Vec<_>, Vec<usize>) = (Vec::new(), Vec::new());
    // How many notes the segments hold that the server's log began with and left short.
    let mut short = 0;
    for off in [true, false] {
        let path = base.join(if off { "off.sky.log" } else { "waited.sky.log" });
        let mut world = served(&prog, &path, off);
        // Segments of many notes, and no event kept in memory past a checkpoint, so the world lets go of the places
        // in a segment once the archive took it.
        world.segment_bytes(300_000);
        world.keep_events(0);
        let (mut archived, mut many, mut forgotten) = (0, 0, Vec::new());
        for round in 0..people {
            let who = format!("caller-{round}");
            assert!(world.call("keep", &who, vec![Value::text(format!("a note of {who}").as_str())], None).ok());
            if round % 40 != 39 {
                continue;
            }
            turn(&mut world);
            let turn_at = round / 40;
            let taken = records(&path);
            let notes: u64 = taken[archived..].iter().map(|record| record.events).sum();
            // The turn in which the archive took a segment went through a thousand of its places and as many as
            // the turn added, which are fewer than the two of each of 720 notes: on a server some are left, and
            // nothing else of this program is ever due. Of a segment left short, none are.
            let took = 2 * notes > 1024 + 2 * 40;
            let forget = if off { took } else { forgets.contains(&turn_at) };
            let left = world.next_due().is_some();
            assert_eq!(left, off && took, "the archive took {notes} notes, off: {off}");
            if left && many > 0 {
                let lock = world.close_log().expect("the lock of the log");
                world.reopen_log(&path, lock).expect("the log opens again");
                assert!(world.next_due().is_some(), "what is left to go through is left by a log closed and opened");
            }
            archived = taken.len();
            many += usize::from(took);
            if off && !took {
                short += usize::try_from(notes).expect("a count");
            }
            if forget {
                // A segment holds the notes of 720 people: one near its start, one near its end, which is gone
                // through last, and the last to keep a note, which is in no segment the archive took.
                let segment = short + 720 * (forgotten.len() / 3);
                for who in [segment + 10, segment + 700, round] {
                    let who = format!("caller-{who}");
                    assert!(world.call("forget_me", &who, Vec::new(), None).ok(), "{who} is forgotten");
                    forgotten.push(who);
                }
                turn(&mut world);
                assert_eq!(world.next_due(), None, "the turn after went through what was left");
                if off {
                    forgets.push(turn_at);
                }
            }
        }
        turn(&mut world);
        assert!(
            forgotten.len() >= 6,
            "the archive took segments {} times, off the world's thread: {off}",
            forgotten.len() / 3
        );
        let history = |world: &World| -> Vec<String> {
            world.history().expect("the history reads").iter().map(|event| format!("{event:?}")).collect()
        };
        let live = (count(&world), shown(&world, "notes"), history(&world));
        drop(world);
        assert_eq!(subjects(&path).len(), people - forgotten.len(), "each person forgotten has no key");
        let again = World::open(&prog, &path, Ids::Seeded(5)).expect("the log opens");
        assert!((count(&again), shown(&again, "notes"), history(&again)) == live, "off the world's thread: {off}");
        drop(again);
        read.push(live);
    }
    assert!(read[0] == read[1], "the days read from one log and from the other");
    let _ = std::fs::remove_dir_all(&base);
}

// The events a checkpoint stands for are let go of by the world that takes it, a note of a person forgotten since
// among them. They are on the store alone, as they were written, sealed with the key the forget deleted: no forget
// writes them again, and they read as forgotten.
#[test]
fn a_forget_leaves_the_events_a_checkpoint_being_written_stands_for_sealed_with_no_key() {
    let base = folder("off-world-forget-events");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = served(&prog, &path, true);
    // One segment, so the archive takes none of them; and no event kept in memory past a checkpoint, so one that is
    // taken lets go at once of the events it stands for.
    world.segment_bytes(64 << 20);
    world.keep_events(0);
    a_crowd(&mut world);
    for round in 0..8 {
        let who = format!("late-{round}");
        let session = world.session(&who, None);
        assert!(world.call("keep", &who, vec![Value::text(format!("a note of {who}").as_str())], None).ok());
        a_long_turn(&mut world, round);
        assert!(world.call("forget_me", &who, Vec::new(), Some(session.clone())).ok(), "{who} is forgotten");
        turn(&mut world);
        let (_, read) = Store::open(&path, Reading::Look).expect("the log reads");
        let sealed =
            |frame: &Value| frame.any(&|item| matches!(item, Value::Locked(locked) if locked.subject == session));
        assert!(read.frames.iter().any(sealed), "the event of {who} is as it was written");
        assert!(!subjects(&path).contains(&session.key()), "the key of {who} is deleted");
    }
    let live = (count(&world), shown(&world, "notes"));
    drop(world);
    assert_eq!(subjects(&path).len(), 600 + 1, "each person forgotten has no key");
    let again = World::open(&prog, &path, Ids::Seeded(5)).expect("the log opens");
    assert_eq!((count(&again), shown(&again, "notes")), live);
    assert_eq!(notes_forgotten(&again), 8, "the note of each person forgotten reads as forgotten");
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

// A world let go of while a thread writes its checkpoint waits for it, and so does one that closes its log for
// another to open: the checkpoint of the last turn is there, whole, when the log is no longer the world's, and the
// log opens with every commit of every turn.
#[test]
fn a_world_let_go_of_while_its_checkpoint_is_written_leaves_a_log_that_opens() {
    let base = folder("off-world-let-go");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = served(&prog, &path, true);
    a_crowd(&mut world);
    drop(world);
    for round in 0..8 {
        let mut world = served(&prog, &path, true);
        assert_eq!(count(&world), Some(Value::Int(25 * i64::try_from(round).expect("a count"))), "round {round}");
        a_long_turn(&mut world, round);
        // One round the world is dropped, the other it closes its log and goes on without it.
        let lock = if round % 2 == 0 { None } else { world.close_log() };
        assert_eq!(lock.is_some(), round % 2 == 1);
        if lock.is_none() {
            drop(world);
        }
        let (of, last) = newest_checkpoint(&path);
        assert_eq!(of, Some(last), "the checkpoint of the last turn of round {round}");
        assert!(files_in(&path.join("checkpoints"), "tmp").is_empty(), "a checkpoint left half written");
    }
    let again = World::open(&prog, &path, Ids::Seeded(5)).expect("the log opens");
    assert_eq!(count(&again), Some(Value::Int(8 * 25)));
    assert_eq!(seqs(&again).len(), 600 + 8 * 33);
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}
