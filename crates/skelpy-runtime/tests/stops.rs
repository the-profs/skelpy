//! The log stopped at each change it makes to the disk, one after another, as a process that ends there leaves it, and
//! refused one of them alone, as a disk that is full for a moment refuses it: whatever step it is, the log opens again,
//! holds every commit that was answered, gives back nothing a forget that was answered cleared, and goes on.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::disk::{Refusal, refuse, steps};
use skelpy_runtime::log::before::before_of;
use skelpy_runtime::log::keyfile::KeyFile;
use skelpy_runtime::log::restore::{Keep, restore};
use skelpy_runtime::log::store::{Reading, Store, Trouble};
use skelpy_runtime::world::{Ids, World};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PROGRAM: &str = "record Note {
  id: Id
  personal body of id: Text
}

shared notes: List[Note] = []
shared count = 0

effect write(personal body of caller: Text) {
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

const DAY_LONG: &str = "purpose help \"Helping a person\"
record Note {
  id: Id
  owner: Id
  personal text of owner: Text keep 1.day for help
}
shared notes: List[Note] = []
shared count = 0
effect write(personal text of caller: Text) for help {
  allow anyone
  notes[caller] <- Note { id: caller, owner: caller, text: text }
}
effect bump() {
  allow anyone
  count <- count + 1
}
";

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

fn folder(what: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-stops-{what}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("a folder");
    base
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

// A world on its log with small segments and frequent checkpoints, so a few calls begin segments and archive them.
fn opened(prog: &Arc<Program>, path: &Path) -> Result<World, Vec<String>> {
    let mut world = World::open(prog, path, Ids::Seeded(5))?;
    world.logs.echo = false;
    world.segment_bytes(600);
    world.checkpoint_every(4);
    Ok(world)
}

fn count(world: &World) -> i64 {
    match world.read("count") {
        Some(Value::Int(n)) => *n,
        other => panic!("the count is {other:?}"),
    }
}

fn person(name: &str) -> Value {
    let mut id = [0u8; 16];
    id[..name.len()].copy_from_slice(name.as_bytes());
    Value::Id(id)
}

fn write(world: &mut World, name: &str, text: &str) -> bool {
    world.call("write", name, vec![Value::text(text)], Some(person(name))).ok()
}

fn body(world: &World, name: &str, field: &str) -> Option<Value> {
    let notes = world.read("notes")?.items().iter().find(|note| note.field("id") == Some(&person(name)))?.clone();
    notes.field(field).map(|value| value.reveal().clone())
}

// What is done on the folder `base` holds, stopped before each change it makes to the disk, and then refused each alone,
// each on a copy of the folder; and what is there after, looked at.
fn at_each_step<T>(base: &Path, act: impl Fn(&Path) -> T, look: impl Fn(&Path, T, &str)) {
    let start = base.join("start");
    fs::create_dir_all(&start).expect("a folder");
    let whole = base.join("whole");
    copy_tree(&start, &whole);
    refuse(None);
    let done = act(&whole);
    let all = steps();
    assert!(all > 0, "it changes the disk");
    look(&whole, done, "not stopped");
    for step in 1..=all {
        for refusal in [Refusal::From(step), Refusal::Only(step)] {
            let at = base.join(format!("{refusal:?}"));
            copy_tree(&start, &at);
            refuse(Some(refusal));
            let done = act(&at);
            refuse(None);
            look(&at, done, &format!("{refusal:?} of {all}"));
            fs::remove_dir_all(&at).expect("a removal");
        }
    }
    let _ = fs::remove_dir_all(base);
}

// A log that opens, says at least the calls that were answered and at most one more, and goes on.
fn goes_on(prog: &Arc<Program>, log: &Path, answered: i64, what: &str) {
    let mut world = opened(prog, log).unwrap_or_else(|why| panic!("{what}: the log does not open: {why:?}"));
    let held = count(&world);
    assert!((answered..=answered + 1).contains(&held), "{what}: {answered} calls were answered, and it holds {held}");
    for _ in 0..3 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok(), "{what}: it goes on");
    }
    drop(world);
    let world = opened(prog, log).unwrap_or_else(|why| panic!("{what}: it does not open again: {why:?}"));
    assert_eq!(count(&world), held + 3, "{what}");
    drop(world);
    World::reading(prog, log).unwrap_or_else(|why| panic!("{what}: it does not read whole: {why:?}"));
}

#[test]
fn a_log_begun_opens_whatever_step_of_its_beginning_a_stop_cut() {
    let prog = compiled(PROGRAM);
    at_each_step(
        &folder("begin"),
        |at| {
            let Ok(mut world) = opened(&prog, &at.join("app.log")) else { return 0 };
            i64::from(world.call("bump", "bruno", Vec::new(), None).ok())
        },
        |at, answered, what| goes_on(&prog, &at.join("app.log"), answered, what),
    );
}

#[test]
fn a_log_that_begins_segments_and_archives_them_opens_whatever_step_a_stop_cut() {
    let prog = compiled(PROGRAM);
    let base = folder("segments");
    fs::create_dir_all(base.join("start")).expect("a folder");
    let mut world = opened(&prog, &base.join("start").join("app.log")).expect("made");
    for _ in 0..6 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    drop(world);
    at_each_step(
        &base,
        |at| {
            let Ok(mut world) = opened(&prog, &at.join("app.log")) else { return 6 };
            for _ in 0..9 {
                if !world.call("bump", "bruno", Vec::new(), None).ok() {
                    // The commits after one the disk refused are refused too, and none is written after it.
                    assert!(!world.call("bump", "bruno", Vec::new(), None).ok());
                    return count(&world) - 1;
                }
            }
            count(&world)
        },
        |at, answered, what| goes_on(&prog, &at.join("app.log"), answered, what),
    );
}

// Before a program that says other kinds writes, the log is kept as the one before left it.
#[test]
fn a_log_kept_for_the_version_before_is_whole_or_not_there_whatever_step_a_stop_cut() {
    let prog = compiled(PROGRAM);
    let next = compiled(&PROGRAM.replace("shared count = 0", "shared count = 0\nshared marks: List[Note] = []"));
    let base = folder("before");
    fs::create_dir_all(base.join("start")).expect("a folder");
    let mut world = opened(&prog, &base.join("start").join("app.log")).expect("made");
    for _ in 0..9 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    drop(world);
    assert!(base.join("start/app.log/archive").is_dir(), "the archive is kept too");
    at_each_step(
        &base,
        |at| {
            let Ok(mut world) = opened(&next, &at.join("app.log")) else { return 9 };
            9 + i64::from(world.call("bump", "bruno", Vec::new(), None).ok())
        },
        |at, answered, what| {
            let log = at.join("app.log");
            goes_on(&next, &log, answered, what);
            let kept = World::reading(&prog, &before_of(&log)).unwrap_or_else(|why| panic!("{what}: {why:?}"));
            assert_eq!(count(&kept), 9, "{what}");
        },
    );
}

#[test]
fn a_forget_is_whole_whatever_step_a_stop_cut() {
    let prog = compiled(PROGRAM);
    let base = folder("forget");
    fs::create_dir_all(base.join("start")).expect("a folder");
    let mut world = opened(&prog, &base.join("start").join("app.log")).expect("made");
    for n in 0..5 {
        assert!(write(&mut world, "anna", &format!("anna {n}")) && write(&mut world, "bruno", &format!("bruno {n}")));
    }
    drop(world);
    at_each_step(
        &base,
        |at| {
            let Ok(mut world) = opened(&prog, &at.join("app.log")) else { return (false, false) };
            // A turn of a server: a call before the forget, the forget, and the person back after it.
            world.hold_commits();
            let _ = write(&mut world, "anna", "anna last");
            let _ = world.call("forget_me", "anna", Vec::new(), Some(person("anna")));
            let back = write(&mut world, "anna", "anna is back");
            (world.write_held().is_ok(), back)
        },
        |at, (answered, _), what| {
            let log = at.join("app.log");
            let shown = |world: &World| body(world, "anna", "body");
            let mut world = opened(&prog, &log).unwrap_or_else(|why| panic!("{what}: it does not open: {why:?}"));
            let held = shown(&world);
            let history = format!("{:?}", world.history().unwrap_or_else(|why| panic!("{what}: {why}")));
            if answered {
                assert_eq!(held, Some(Value::text("anna is back")), "{what}");
            }
            let forgot = history.contains("forget_me");
            assert!(forgot || !answered, "{what}: the forget was answered");
            if forgot {
                // Whether or not the stop left the segments that held her values to write again, none opens.
                assert!(!history.contains("anna 0") && !history.contains("anna last"), "{what}: {history}");
                let back = held == Some(Value::text("anna is back"));
                assert!(back || held == Some(Value::Forgotten), "{what}: {held:?}");
                assert_eq!(world.forgotten(&person("anna")), !back, "{what}");
            }
            assert_eq!(body(&world, "bruno", "body"), Some(Value::text("bruno 4")), "{what}");
            assert!(write(&mut world, "anna", "anna again"), "{what}: it goes on");
            drop(world);
            let world = opened(&prog, &log).unwrap_or_else(|why| panic!("{what}: it does not open again: {why:?}"));
            assert_eq!(shown(&world), Some(Value::text("anna again")), "{what}");
            let looked = World::reading(&prog, &log).unwrap_or_else(|why| panic!("{what}: {why:?}"));
            let history = format!("{:?}", looked.history().expect("it reads"));
            assert!(!forgot || !history.contains("anna 0"), "{what}: her first key does not come back");
        },
    );
}

// A forget that is the first event a program writes: the root is written again before it, for the records and the
// kinds the program says, and names nobody by an event the disk does not hold yet. A stop between the two leaves a
// log the forget is not in, whose person keeps her key and what it opens.
#[test]
fn a_forget_that_is_the_first_event_of_a_program_is_whole_or_not_there_whatever_step_a_stop_cut() {
    let prog = compiled(PROGRAM);
    let next = compiled(&PROGRAM.replace("shared count = 0", "shared count = 0\nshared marks: List[Note] = []"));
    let base = folder("forget-first");
    fs::create_dir_all(base.join("start")).expect("a folder");
    let mut world = opened(&prog, &base.join("start").join("app.log")).expect("made");
    for n in 0..5 {
        assert!(write(&mut world, "anna", &format!("anna {n}")) && write(&mut world, "bruno", &format!("bruno {n}")));
    }
    drop(world);
    at_each_step(
        &base,
        |at| {
            let Ok(mut world) = opened(&next, &at.join("app.log")) else { return false };
            let answered = world.call("forget_me", "anna", Vec::new(), Some(person("anna"))).ok();
            // The root written before the event is of the events before it, and the world that wrote it is not: it
            // says whom it forgot as soon as it answers, and so does what it writes next.
            assert!(!answered || world.forgotten(&person("anna")), "the world says whom it forgot");
            answered
        },
        |at, answered, what| {
            let log = at.join("app.log");
            let mut world = opened(&next, &log).unwrap_or_else(|why| panic!("{what}: it does not open: {why:?}"));
            let history = format!("{:?}", world.history().unwrap_or_else(|why| panic!("{what}: {why}")));
            let forgot = history.contains("forget_me");
            assert!(forgot || !answered, "{what}: the forget was answered");
            assert_eq!(world.forgotten(&person("anna")), forgot, "{what}");
            let held = if forgot { Value::Forgotten } else { Value::text("anna 4") };
            assert_eq!(body(&world, "anna", "body"), Some(held), "{what}");
            assert_eq!(history.contains("anna 0"), !forgot, "{what}: {history}");
            assert_eq!(body(&world, "bruno", "body"), Some(Value::text("bruno 4")), "{what}");
            assert!(write(&mut world, "anna", "anna again"), "{what}: it goes on");
            drop(world);
            let world = opened(&next, &log).unwrap_or_else(|why| panic!("{what}: it does not open again: {why:?}"));
            assert_eq!(body(&world, "anna", "body"), Some(Value::text("anna again")), "{what}");
        },
    );
}

#[test]
fn a_restore_leaves_the_log_or_the_copy_whatever_step_a_stop_cut() {
    let prog = compiled(PROGRAM);
    let base = folder("restore");
    let (start, log) = (base.join("start"), base.join("start").join("app.log"));
    fs::create_dir_all(&start).expect("a folder");
    let mut world = opened(&prog, &log).expect("made");
    assert!(write(&mut world, "anna", "anna first") && write(&mut world, "bruno", "bruno first"));
    for _ in 0..3 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    world.copy_log(&start.join("copy.log").display().to_string()).expect("a copy");
    // Since the copy: more calls, enough to archive, anna forgotten, and carla come, whose key is made after the copy's
    // last event.
    for _ in 0..30 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    assert!(world.call("forget_me", "anna", Vec::new(), Some(person("anna"))).ok());
    assert!(write(&mut world, "carla", "carla first"));
    assert_eq!(world.root().forgotten.names(), vec![person("anna").key()]);
    let root = skelpy_runtime::log::store::read_root(&log).expect("a root");
    assert_eq!(root.field("forgotten").map(|people| people.items().len()), Some(1), "its root says who it forgot");
    assert!(log.join("archive").is_dir(), "the log archived, and the copy has no archive");
    drop(world);
    at_each_step(
        &base,
        |at| restore(&at.join("app.log"), &at.join("copy.log"), Keep::Lacked).is_ok(),
        |at, answered, what| {
            let log = at.join("app.log");
            let mut world = opened(&prog, &log).unwrap_or_else(|why| panic!("{what}: it does not open: {why:?}"));
            let held = count(&world);
            assert!(held == 3 || (held == 33 && !answered), "{what}: {held}");
            assert!(!log.join("restored").exists(), "{what}");
            // The log the copy took the place of is whole beside it, and holds nothing of anna.
            let replaced = at.join("app.log.replaced");
            assert_eq!(replaced.exists(), held == 3, "{what}");
            if held == 3 {
                let kept = World::reading(&prog, &replaced).unwrap_or_else(|why| panic!("{what}: {why:?}"));
                assert_eq!(count(&kept), 33, "{what}");
                assert_eq!(body(&kept, "anna", "body"), Some(Value::Forgotten), "{what}");
            }
            assert_eq!(body(&world, "anna", "body"), Some(Value::Forgotten), "{what}: she stays forgotten");
            assert!(world.forgotten(&person("anna")), "{what}: {:?} {:?}", world.root().forgotten, world.waiting());
            assert_eq!(body(&world, "bruno", "body"), Some(Value::text("bruno first")), "{what}");
            // Carla's key is of a time the copy does not know: what she writes now opens all the same.
            assert!(write(&mut world, "carla", "carla again"), "{what}");
            drop(world);
            let world = opened(&prog, &log).unwrap_or_else(|why| panic!("{what}: it does not open again: {why:?}"));
            assert_eq!(body(&world, "carla", "body"), Some(Value::text("carla again")), "{what}");
        },
    );
}

// A copy made over another: whatever a stop cut, a copy that is whole is there, the new one or the one before.
#[test]
fn a_copy_over_another_leaves_one_that_is_whole_whatever_step_a_stop_cut() {
    let prog = compiled(PROGRAM);
    let base = folder("copy-over");
    let start = base.join("start");
    fs::create_dir_all(&start).expect("a folder");
    let mut world = opened(&prog, &start.join("app.log")).expect("made");
    assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    world.copy_log(&start.join("copy.log").display().to_string()).expect("a copy");
    for _ in 0..9 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    drop(world);
    let made = |at: &Path| {
        let world = opened(&prog, &at.join("app.log")).ok()?;
        world.copy_log(&at.join("copy.log").display().to_string()).ok()
    };
    at_each_step(&base, made, |at, copied, what| {
        let whole = |name: &str| World::reading(&prog, &at.join(name)).ok().map(|world| count(&world));
        match copied {
            Some(copied) => {
                assert_eq!(copied.replaced, None, "{what}");
                assert_eq!(whole("copy.log"), Some(10), "{what}");
            }
            None => assert!(
                ["copy.log", "copy.log.old"].iter().any(|name| matches!(whole(name), Some(1 | 10))),
                "{what}: no copy is whole"
            ),
        }
        // The next copy is made whatever the one before left.
        assert!(made(at).is_some(), "{what}");
        assert_eq!(whole("copy.log"), Some(10), "{what}");
        assert!(!at.join("copy.log.old").exists() && !at.join("copy.log.copy").exists(), "{what}");
    });
}

#[test]
fn a_restore_of_an_earlier_build_that_stopped_between_its_moves_is_finished_or_undone() {
    let base = folder("earlier-restore");
    let prog = compiled(PROGRAM);
    let log = base.join("app.log");
    let mut world = opened(&prog, &log).expect("made");
    assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    world.copy_log(&base.join("copy.log").display().to_string()).expect("a copy");
    for _ in 0..4 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    drop(world);
    let parts = ["root", "segments", "checkpoints"];
    // Stopped after so many of its moves: the log's own parts aside, and then the copy's into their places.
    for moves in 1..6 {
        for copy_there in [true, false] {
            let at = base.join(format!("{moves}-{copy_there}"));
            copy_tree(&log, &at.join("app.log"));
            copy_tree(&base.join("copy.log"), &at.join("app.log.restoring"));
            for part in parts.iter().take(moves) {
                fs::rename(at.join("app.log").join(part), at.join("app.log").join(format!("{part}.old")))
                    .expect("aside");
            }
            for part in parts.iter().take(moves.saturating_sub(3)) {
                fs::rename(at.join("app.log.restoring").join(part), at.join("app.log").join(part)).expect("moved");
            }
            if !copy_there {
                if moves > 3 {
                    continue;
                }
                fs::remove_dir_all(at.join("app.log.restoring")).expect("the copy gone");
            }
            let world = opened(&prog, &at.join("app.log")).unwrap_or_else(|why| panic!("{moves} moves: {why:?}"));
            assert_eq!(count(&world), if copy_there { 1 } else { 5 }, "{moves} moves, the copy there: {copy_there}");
            assert!(!at.join("app.log").join("root.old").exists());
        }
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_segment_an_earlier_build_had_begun_when_it_stopped_is_taken_as_not_begun() {
    let prog = compiled(PROGRAM);
    let base = folder("short");
    for length in 0..12 {
        let log = base.join(format!("{length}.log"));
        let mut world = opened(&prog, &log).expect("made");
        for _ in 0..2 {
            assert!(world.call("bump", "bruno", Vec::new(), None).ok());
        }
        drop(world);
        let head = [b"SKS1".as_slice(), &3u64.to_le_bytes()].concat();
        fs::write(log.join("segments").join(format!("{:016}.seg", 3)), &head[..length]).expect("a segment begun");
        goes_on(&prog, &log, 2, &format!("{length} bytes"));
        // And of a log whose first segment was begun, or was not, when its root was written.
        let first = base.join(format!("{length}.first.log"));
        drop(opened(&prog, &first).expect("made"));
        let segment = first.join("segments").join(format!("{:016}.seg", 1));
        fs::write(&segment, &head[..length]).expect("a segment begun");
        if length == 0 {
            fs::remove_file(&segment).expect("a segment not begun");
        }
        goes_on(&prog, &first, 0, &format!("the first, {length} bytes"));
    }
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_folder_that_is_no_log_is_not_made_one() {
    let prog = compiled(PROGRAM);
    let base = folder("other");
    fs::write(base.join("letters.txt"), b"mine").expect("a file");
    let why = opened(&prog, &base).err().expect("refused").join("\n");
    assert!(why.contains("letters.txt"), "{why}");
    assert_eq!(fs::read(base.join("letters.txt")).expect("still there"), b"mine");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_changed_length_of_a_frame_is_damage_and_deletes_nothing_after_it() {
    let prog = compiled(PROGRAM);
    let base = folder("length");
    let log = base.join("app.log");
    let mut world = World::open(&prog, &log, Ids::Seeded(5)).expect("made");
    world.logs.echo = false;
    for _ in 0..6 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    drop(world);
    let segment = log.join("segments").join(format!("{:016}.seg", 1));
    let bytes = fs::read(&segment).expect("the segment");
    let second = 12 + 8 + skelpy_core::log::frame::frame_length(&bytes, 12).expect("a frame");
    for bit in 0..32 {
        let mut changed = bytes.clone();
        changed[second + bit / 8] ^= 1 << (bit % 8);
        fs::write(&segment, &changed).expect("a write");
        match Store::open(&log, Reading::FromCheckpoint) {
            Err(Trouble::Damage(why)) => assert!(why.contains(&format!("byte {second}")), "{why}"),
            other => panic!("bit {bit}: {:?}", other.map(|(_, opened)| opened.cut)),
        }
        assert_eq!(fs::read(&segment).expect("the segment"), changed, "bit {bit}: nothing is cut");
    }
    // A write a crash cut is cut away, and said.
    fs::write(&segment, &bytes[..bytes.len() - 5]).expect("a write");
    let world = World::open(&prog, &log, Ids::Seeded(5)).expect("it opens");
    assert!(world.logs.lines.iter().any(|line| line.starts_with("log: trimmed ") && line.ends_with("lost 1 event")));
    let _ = fs::remove_dir_all(&base);
}

// The wall clock of this test's thread.
thread_local! {
    static KEPT: std::cell::Cell<i64> = const { std::cell::Cell::new(1_700_000_000_000) };
}

fn kept_now() -> i64 {
    KEPT.get()
}

#[test]
fn a_day_that_ends_while_the_server_is_down_or_holds_its_commits_leaves_a_log_that_opens() {
    let prog = compiled(DAY_LONG);
    let base = folder("day");
    fs::create_dir_all(base.join("start")).expect("a folder");
    KEPT.set(1_700_000_000_000);
    let mut world = opened(&prog, &base.join("start").join("app.log")).expect("made");
    world.start_clock(kept_now);
    assert!(write(&mut world, "anna", "anna's note"));
    drop(world);
    // The server starts again days after, and clears what the day kept in a turn that holds its commits.
    KEPT.set(1_700_000_000_000 + 5 * 86_400_000);
    at_each_step(
        &base,
        |at| {
            let Ok(mut world) = opened(&prog, &at.join("app.log")) else { return 0 };
            world.start_clock(kept_now);
            world.hold_commits();
            world.tick().expect("the clock moves");
            let _ = world.call("bump", "bruno", Vec::new(), Some(person("bruno")));
            i64::from(world.write_held().is_ok())
        },
        |at, answered, what| {
            let log = at.join("app.log");
            let mut world = opened(&prog, &log).unwrap_or_else(|why| panic!("{what}: it does not open: {why:?}"));
            world.start_clock(kept_now);
            world.tick().expect("the clock moves");
            assert_eq!(body(&world, "anna", "text"), Some(Value::Forgotten), "{what}");
            assert!(count(&world) >= answered, "{what}");
            drop(world);
            let keys = KeyFile::open(&log.join("keys")).expect("the keys");
            assert!(
                !keys.keys().subjects().iter().any(|subject| subject.contains('@')),
                "{what}: the day's key is gone"
            );
            goes_on(&prog, &log, count(&World::reading(&prog, &log).expect("it reads")), what);
        },
    );
}
