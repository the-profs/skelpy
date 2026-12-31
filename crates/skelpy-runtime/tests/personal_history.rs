//! A log whose events hold people's values (docs/spec/log.md, "A checkpoint" and "The archive"): the checkpoints keep
//! where each person's values are only in the events not yet archived, so they do not grow with the history and keep
//! their spacing, and the segments of the log are archived as they are of a log without a person; a forget of a person
//! whose events are both in the archive and not still clears them all.

use skelpy_core::check::program::Program;
use skelpy_core::log::frame::{Found, read_value_frame};
use skelpy_core::log::why::why_history;
use skelpy_core::value::Value;
use skelpy_runtime::log::archive::Archive;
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

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0;
    Arc::new(prog.map_err(|why| format!("{why:?}")).expect("it compiles"))
}

fn folder(what: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-personal-history-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

fn opened(prog: &Arc<Program>, path: &Path) -> World {
    let mut world = World::open(prog, path, Ids::Seeded(5)).expect("the log opens");
    world.logs.echo = false;
    world.segment_bytes(2000);
    world.checkpoint_every(20);
    world
}

fn files_in(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|found| found == ext))
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

// What a log on disk is: how many live segments it has, and the size of its last checkpoint.
fn measured(path: &Path) -> (usize, u64) {
    let live = files_in(&path.join("segments"), "seg").len();
    let last = files_in(&path.join("checkpoints"), "ckp").pop().expect("a checkpoint");
    (live, std::fs::metadata(&last).map_or(0, |meta| meta.len()))
}

// The last event of the archive, read from its chain.
fn archived(path: &Path) -> i64 {
    let archive = Archive::read(path).expect("the chain reads");
    archive.map_or(0, |archive| i64::try_from(archive.archived_until()).expect("a number"))
}

// The newest checkpoint's file, and the events its marks say people's values are in.
fn newest_marks(path: &Path) -> Option<(PathBuf, Vec<i64>)> {
    let file = files_in(&path.join("checkpoints"), "ckp").pop()?;
    let bytes = std::fs::read(&file).expect("the checkpoint");
    let Found::Frame(value, _) = read_value_frame(&bytes, 20, None) else { panic!("the checkpoint reads") };
    let mut marked = Vec::new();
    for pair in value.field("marks").unwrap_or(&Value::None).items().iter() {
        for place in pair.items().iter().nth(1).unwrap_or(&Value::None).items().iter() {
            let Value::Text(place) = place else { continue };
            let seq = place.strip_prefix("log:").and_then(|rest| rest.split(':').next()?.parse().ok());
            marked.push(seq.expect("a place in the log"));
        }
    }
    Some((file, marked))
}

// Each of `people` writes a new note of their own, in turn, with a bump between; each checkpoint written meanwhile says
// where people's values are only in the events the archive did not hold when it was written. How many places the
// last says.
fn checked_notes(world: &mut World, path: &Path, people: std::ops::Range<usize>) -> usize {
    let mut places = 0;
    for n in people {
        let before = (archived(path), newest_marks(path).map(|(file, _)| file));
        notes_of(world, n..n + 1);
        if let Some((_, marked)) = newest_marks(path).filter(|(file, _)| Some(file) != before.1.as_ref()) {
            assert!(marked.iter().all(|seq| *seq > before.0), "a mark of an archived event, before {}", before.0);
            places = marked.len();
        }
    }
    places
}

// Each of `people` writes a new note of their own, in turn, with a bump between, so every other event holds a person's.
fn notes_of(world: &mut World, people: std::ops::Range<usize>) -> Vec<Value> {
    let mut ids = Vec::new();
    for n in people {
        let name = format!("person{n}");
        ids.push(world.session(&name, None));
        let note = format!("note {} of {name}", world.seq());
        assert!(world.call("keep", &name, vec![Value::text(note.as_str())], None).ok());
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    ids
}

// A log whose people come back: the state stays as large, and so do its checkpoints, however long the log, and its old
// segments are archived as they fill; each checkpoint says where people's values are only in the events after the
// archive.
#[test]
fn checkpoints_of_a_log_whose_events_hold_people_s_values_do_not_grow_with_the_history() {
    let base = folder("same");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    let mut early_places = 0;
    for _ in 0..10 {
        early_places = checked_notes(&mut world, &path, 0..50);
    }
    let (early_live, early_checkpoint) = measured(&path);
    let early_archived = archived(&path);
    let mut late_places = 0;
    for _ in 0..30 {
        late_places = checked_notes(&mut world, &path, 0..50);
    }
    let (late_live, late_checkpoint) = measured(&path);
    drop(world);
    assert!(archived(&path) > early_archived, "the log goes on archiving");
    assert!(late_places <= early_places + early_places / 2, "{early_places} -> {late_places} places");
    assert!(late_checkpoint <= early_checkpoint + early_checkpoint / 4, "{early_checkpoint} -> {late_checkpoint}");
    assert!(late_live <= early_live + 2, "{early_live} -> {late_live} live segments");
    let _ = std::fs::remove_dir_all(&base);
}

// A log of new people: the state grows with them, and the checkpoints with it, but what they say of the events stays of
// the events after the archive, and the log grows between two by the state alone, so its live segments hold about
// twice the state.
#[test]
fn checkpoints_of_a_log_of_new_people_grow_with_the_state_and_not_with_the_events() {
    let base = folder("new");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    checked_notes(&mut world, &path, 0..2000);
    let (_, checkpoint) = measured(&path);
    drop(world);
    let live_bytes: u64 = files_in(&path.join("segments"), "seg")
        .iter()
        .map(|file| std::fs::metadata(file).map_or(0, |meta| meta.len()))
        .sum();
    assert!(live_bytes <= 3 * checkpoint + 2000, "{live_bytes} live bytes, a checkpoint of {checkpoint}");
    let _ = std::fs::remove_dir_all(&base);
}

// A program that keeps its log thirty days, whose person has a note in the archive, which the world opened again does
// not hold, and one after it: a forget clears the one, and the archive's notes have the other removed, though the
// world no longer said where it was.
#[test]
fn a_forget_of_a_person_with_events_in_the_archive_and_after_it_clears_both() {
    let base = folder("forget");
    let path = base.join("app.sky.log");
    let prog = compiled(&format!("{PROGRAM}\nlog keep 30.days\n"));
    let mut world = opened(&prog, &path);
    let anna = world.session("anna", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's first note")], None).ok());
    let first = world.seq();
    for _ in 0..45 {
        world.advance(DAY).expect("the clock moves");
        for _ in 0..10 {
            assert!(world.call("bump", "bruno", Vec::new(), None).ok());
        }
    }
    drop(world);
    let mut world = opened(&prog, &path);
    assert!(!world.log().iter().any(|event| event.seq == first), "the first note's event is not in memory");
    assert!(world.call("keep", "anna", vec![Value::text("anna's second note")], Some(anna.clone())).ok());
    let second = world.seq();
    checked_notes(&mut world, &path, 0..30);
    assert!(first <= archived(&path), "the first note's event is archived");
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
    world.advance(DAY).expect("the clock moves");
    notes_of(&mut world, 30..60);
    assert!(world.forgotten(&anna));
    drop(world);
    let looked = World::reading(&prog, &path).expect("it reads");
    let history = looked.history().expect("the history");
    assert!(!history.iter().any(|event| event.seq == first), "the first note's event is removed from the archive");
    let event = history.iter().find(|event| event.seq == second).expect("the second note's event");
    assert_eq!(event.args.items().first(), Some(&Value::Forgotten), "{}", event.args.show());
    assert!(looked.forgotten(&anna));
    let _ = std::fs::remove_dir_all(&base);
}

// A person's value in an event that a checkpoint stands for and the archive does not hold: a world opened from the
// checkpoint does not hold the event, and each checkpoint it writes says the place still, as one opened from that one
// does. A forget, however many checkpoints later, writes no checkpoint: a world opened from the one of before it reads
// the forget after it, and the next checkpoint says no place. The event reads as forgotten, its key gone.
#[test]
fn a_place_in_an_event_before_a_checkpoint_is_said_by_each_checkpoint_after_it() {
    let base = folder("carried");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let again = |path: &Path| {
        let mut world = World::open(&prog, path, Ids::Seeded(5)).expect("the log opens");
        world.logs.echo = false;
        world.checkpoint_every(20);
        world
    };
    let mut world = again(&path);
    let anna = world.session("anna", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
    let first = world.seq();
    let mut last = None;
    for _ in 0..3 {
        for _ in 0..45 {
            assert!(world.call("bump", "bruno", Vec::new(), None).ok());
        }
        let (file, marked) = newest_marks(&path).expect("a checkpoint");
        assert!(last.as_ref() != Some(&file), "a checkpoint was written since");
        // The event holds the note twice, as what the call was given and as what it wrote.
        assert_eq!(marked, [first, first], "the newest checkpoint says the places of the event, and no other");
        last = Some(file);
        drop(world);
        world = again(&path);
        assert!(!world.log().iter().any(|event| event.seq == first), "the note's event is not in memory");
    }
    assert_eq!(archived(&path), 0, "no event is archived");
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
    assert!(world.forgotten(&anna));
    let (file, marked) = newest_marks(&path).expect("a checkpoint");
    assert!(last == Some(file) && marked == [first, first], "the checkpoint of before the forget is as it was");
    drop(world);
    world = again(&path);
    assert!(world.forgotten(&anna), "a world opened from the checkpoint of before the forget reads the forget");
    for _ in 0..45 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    let (file, marked) = newest_marks(&path).expect("a checkpoint");
    assert!(last != Some(file) && marked.is_empty(), "the checkpoint after the forget says no place: {marked:?}");
    drop(world);
    let looked = World::reading(&prog, &path).expect("it reads");
    let history = looked.history().expect("the history");
    let event = history.iter().find(|event| event.seq == first).expect("the note's event");
    assert_eq!(event.args.items().first(), Some(&Value::Forgotten), "{}", event.args.show());
    let _ = std::fs::remove_dir_all(&base);
}

// What `why` and `person` say of a log, looked up, and as the log read whole says it: each must be the same.
fn looked_up_as_read_whole(prog: &Arc<Program>, path: &Path, people: &[Value]) {
    let whole = World::reading(prog, path).expect("it reads whole");
    let looked = World::looking_up(prog, path).expect("it is looked up");
    let history = whole.history().expect("the history");
    let mut paths = vec!["count".to_string(), "notes".to_string()];
    for who in people {
        paths.push(format!("notes[{}]", who.key()));
        paths.push(format!("notes[{}].body", who.key()));
    }
    paths.push(format!("notes[{}]", "0".repeat(32)));
    // The events that may have changed a value, found by the finders of the segments, say what every event says.
    let why = |world: &World, path: &str| {
        let wrote = world.wrote(path)?;
        why_history(prog, &[(None, &wrote)], path, &world.named())
    };
    for path in &paths {
        let want = why_history(prog, &[(None, &history)], path, &whole.named()).expect("why");
        assert_eq!(why(&looked, path).expect("why, looked up"), want, "why {path}");
    }
    assert_eq!(why(&looked, "nothing").err(), why_history(prog, &[(None, &history)], "nothing", &whole.named()).err());
    for who in people.iter().chain([&Value::Id([7; 16])]) {
        let want: Vec<i64> = history.iter().filter(|event| event.caller == *who).map(|event| event.seq).collect();
        let found: Vec<i64> = looked.calls_of(who).expect("the calls").iter().map(|event| event.seq).collect();
        assert_eq!(found, want, "the calls of {}", who.key());
        let args = |events: Vec<&skelpy_core::log::event::Event>| -> Vec<String> {
            events.iter().map(|event| event.args.show()).collect()
        };
        let calls = looked.calls_of(who).expect("the calls");
        assert_eq!(args(calls.iter().collect()), args(history.iter().filter(|event| event.caller == *who).collect()));
    }
}

// `why` and `person` read of a log's archive only the events they look up, by the finder beside each segment, and say
// what they said when they read it whole: of a segment with no finder, as a build before finders archived, they read
// each event, and a server given the log back gives it one.
#[test]
fn why_and_person_look_up_the_events_of_the_archive_and_say_what_the_whole_log_says() {
    let base = folder("why");
    let path = base.join("app.sky.log");
    let prog = compiled(PROGRAM);
    let mut world = opened(&prog, &path);
    let anna = world.session("anna", None);
    let bruno = world.session("bruno", None);
    let mut people = notes_of(&mut world, 0..40);
    for round in 0..300 {
        let (who, name) = if round % 3 == 0 { (&anna, "anna") } else { (&bruno, "bruno") };
        let note = format!("note {round}");
        assert!(world.call("keep", name, vec![Value::text(note.as_str())], Some(who.clone())).ok());
        assert!(world.call("bump", "bruno", Vec::new(), Some(bruno.clone())).ok());
    }
    people.extend([anna.clone(), bruno.clone()]);
    // The server's own world, which holds the events since its checkpoint, says what the log says.
    assert_eq!(
        why_history(&prog, &[(None, &world.wrote("count").expect("found"))], "count", &world.named()).expect("why"),
        why_history(&prog, &[(None, &world.history().expect("all"))], "count", &world.named()).expect("why")
    );
    drop(world);
    let finders = files_in(&path.join("archive"), "find");
    assert!(finders.len() > 10, "{} finders in the archive", finders.len());
    looked_up_as_read_whole(&prog, &path, &people);
    // Without some finders, those segments are read whole; the server gives them back, one a checkpoint.
    for file in finders.iter().step_by(3) {
        std::fs::remove_file(file).expect("removed");
    }
    looked_up_as_read_whole(&prog, &path, &people);
    let mut world = opened(&prog, &path);
    assert!(world.call("forget_me", "anna", Vec::new(), Some(anna.clone())).ok());
    notes_of(&mut world, 40..400);
    drop(world);
    assert_eq!(files_in(&path.join("archive"), "find").len(), files_in(&path.join("archive"), "seg").len());
    looked_up_as_read_whole(&prog, &path, &people);
    let _ = std::fs::remove_dir_all(&base);
}

// Of a log kept thirty days, from whose archive events were removed, `why` and `person` say what the log read whole
// says.
#[test]
fn why_and_person_of_a_log_whose_archive_lost_events_say_what_the_whole_log_says() {
    let base = folder("why-kept");
    let path = base.join("app.sky.log");
    let prog = compiled(&format!("{PROGRAM}\nlog keep 30.days\n"));
    let mut world = opened(&prog, &path);
    let anna = world.session("anna", None);
    let mut people = vec![anna.clone()];
    for day in 0..45 {
        world.advance(DAY).expect("the clock moves");
        let note = format!("note of day {day}");
        assert!(world.call("keep", "anna", vec![Value::text(note.as_str())], Some(anna.clone())).ok());
        people.extend(notes_of(&mut world, 0..4));
    }
    drop(world);
    people.dedup();
    looked_up_as_read_whole(&prog, &path, &people);
    let _ = std::fs::remove_dir_all(&base);
}
