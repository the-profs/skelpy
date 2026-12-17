//! A world on its store does what a world in memory does, and its store holds it: each program of the record of what
//! the first build does (conformance/spec/world.jsonl) replayed on a world opened on a store, held to the record as the
//! world in memory is, and then opened again from the store, which gives the world that the one in memory gives when
//! it starts again from its log: the same state, the same events, the same messages and jobs that wait, and the same
//! people forgotten; and looked at, as `check --log` reads it, the same.

mod common;

use skelpy_core::check::program::Program;
use skelpy_core::log::event::event_value;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, World};

// What a world is, as a start again from its log reads it: each shared value, each event, what waits, and who was
// forgotten. The time a clock moved to with no event after it is not in the log, and neither is an identity handed to
// a window and to nothing else, which the server keeps with the window's account: they are not compared.
fn summary(prog: &Program, world: &World) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for name in prog.shared.keys() {
        out.push((format!("shared {name}"), world.read(name).map_or_else(|| "missing".into(), Value::show)));
    }
    for event in world.history().expect("the history reads") {
        out.push((format!("event {}", event.seq), event_value(&event).show()));
    }
    let root = world.root();
    out.push(("seq".into(), root.seq.to_string()));
    out.push(("forgotten".into(), root.forgotten.join(",")));
    out.push(("waiting".into(), world.waiting().iter().map(Value::show).collect::<Vec<_>>().join(";")));
    out
}

#[test]
fn a_world_on_its_store_is_the_world_in_memory_and_opens_again_as_it_was() {
    let base = std::env::temp_dir().join(format!("skelpy-disk-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder for the stores");
    let mut wrong: Vec<String> = Vec::new();
    let programs = common::recorded();
    for (at, recorded) in programs.iter().enumerate() {
        let path = base.join(format!("{at}.log"));
        let mut world = World::open(&recorded.prog, &path, Ids::Seeded(recorded.seed))
            .unwrap_or_else(|why| panic!("{}: the store is made: {why:?}", recorded.file));
        world.logs.echo = false;
        world.dev.causes = recorded.seed % 2 == 1;
        // A checkpoint as often as the bytes let it, so opening again reads one.
        world.checkpoint_every(1);
        if let Some(why) = common::replay(&mut world, recorded) {
            wrong.push(format!("on its store: {why}"));
            continue;
        }
        // A log has one writer: the world lets go of it before it is opened again.
        let restarted = world.restarted();
        drop(world);
        let again = match World::open(&recorded.prog, &path, Ids::Seeded(recorded.seed)) {
            Ok(again) => again,
            Err(why) => {
                wrong.push(format!("{}: the store does not open again: {why:?}", recorded.file));
                continue;
            }
        };
        // What only looks at the store, as `check --log` does, reads it the same.
        match World::reading(&recorded.prog, &path) {
            Ok(looked) if summary(&recorded.prog, &looked) == summary(&recorded.prog, &again) => {}
            Ok(_) => wrong.push(format!("{}: looked at, the store reads otherwise than opened", recorded.file)),
            Err(why) => wrong.push(format!("{}: looked at, the store does not read: {why:?}", recorded.file)),
        }
        let (want, got) = (summary(&recorded.prog, &restarted), summary(&recorded.prog, &again));
        if want != got {
            let first = want.iter().zip(&got).find(|(a, b)| a != b);
            wrong.push(format!(
                "{}: opened again, it differs from the world started again in memory: {first:?} ({} and {} parts)",
                recorded.file,
                want.len(),
                got.len()
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(
        wrong.is_empty(),
        "{} programs differ:\n{}",
        wrong.len(),
        wrong.iter().take(25).cloned().collect::<Vec<_>>().join("\n")
    );
}

const NOTES: &str = "record Note {\n  id: Id\n  personal body of id: Text\n}\n\nshared notes: List[Note] = []\n\neffect keep(personal body of caller: Text) {\n  allow anyone\n  notes[caller] <- Note { id: caller, body: body }\n}\n\neffect forget_me() {\n  allow anyone\n  forget caller\n}\n";

fn notes() -> std::sync::Arc<Program> {
    compiled(NOTES, &std::env::temp_dir())
}

// A program, its views read from a folder.
fn compiled(text: &str, dir: &std::path::Path) -> std::sync::Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(dir);
    std::sync::Arc::new(
        skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"),
    )
}

// The subjects of the keys a store holds.
fn subjects(path: &std::path::Path) -> Vec<String> {
    let keys = skelpy_runtime::log::keyfile::KeyFile::open(&path.join("keys")).expect("the keys");
    let mut out: Vec<String> = keys.keys().subjects().into_iter().map(str::to_string).collect();
    out.sort();
    out
}

#[test]
fn a_person_s_value_is_sealed_in_the_store_and_a_forget_deletes_their_key_and_clears_their_events() {
    let base = std::env::temp_dir().join(format!("skelpy-forget-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    let anna = world.session("anna", None);
    world.session("bruno", None);
    assert!(world.call("keep", "anna", vec![Value::text("anna's note")], None).ok());
    assert!(world.call("keep", "bruno", vec![Value::text("bruno's note")], None).ok());
    // Each person has a key, and no frame holds their text as it is.
    assert_eq!(subjects(&path).len(), 2);
    let segments = std::fs::read_dir(path.join("segments")).expect("segments");
    let bytes: Vec<u8> = segments.flatten().flat_map(|entry| std::fs::read(entry.path()).expect("a segment")).collect();
    assert!(!bytes.windows(11).any(|window| window == b"anna's note"), "a person's value is sealed");
    assert!(world.call("forget_me", "anna", Vec::new(), None).ok());
    assert_eq!(subjects(&path), vec![world.session("bruno", None).key()], "anna's key is deleted, bruno's kept");
    // A log has one writer: the world lets go of it before it is opened again, and no other process opens it meanwhile.
    let restarted = world.restarted();
    let held = World::open(&prog, &path, Ids::Seeded(7)).err().unwrap_or_default();
    assert_eq!(held, vec![format!("{} is open in process {}", path.display(), std::process::id())]);
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    assert_eq!(summary(&prog, &again), summary(&prog, &restarted));
    assert!(again.root().forgotten.contains(&anna.key()), "the root says anna was forgotten");
    // A crash between the log and the keys: the forget is in the log, its people's keys are not yet deleted. Opening
    // deletes them.
    let mut keys = skelpy_runtime::log::keyfile::KeyFile::open(&path.join("keys")).expect("the keys");
    keys.insert(&anna.key(), &[9u8; 32]).expect("put back");
    keys.sync().expect("on disk");
    drop(keys);
    let seq = again.log().last().map_or(0, |event| event.seq);
    skelpy_runtime::log::keyfile::write_forgets(&path.join("forgets"), &[(anna.key(), seq)]).expect("written");
    drop(again);
    World::open(&prog, &path, Ids::Seeded(7)).expect("opens");
    assert!(!subjects(&path).contains(&anna.key()), "a forget the log holds deletes its people's keys when it opens");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_world_opened_from_a_checkpoint_reads_the_events_before_it_from_the_store_and_a_forget_clears_them_there() {
    let base = std::env::temp_dir().join(format!("skelpy-checkpoint-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(9)).expect("made");
    world.logs.echo = false;
    world.checkpoint_every(1);
    let carla = world.session("carla", None);
    world.session("dario", None);
    for n in 0..40 {
        assert!(world.call("keep", "carla", vec![Value::text(format!("carla {n}").as_str())], None).ok());
        assert!(world.call("keep", "dario", vec![Value::text(format!("dario {n}").as_str())], None).ok());
    }
    let checkpoints = std::fs::read_dir(path.join("checkpoints")).expect("checkpoints").count();
    assert!(checkpoints > 0, "a checkpoint was written");
    let want = summary(&prog, &world.restarted());
    drop(world);
    let mut again = World::open(&prog, &path, Ids::Seeded(9)).expect("opens from its checkpoint");
    again.logs.echo = false;
    assert!(again.log().len() < 80, "the events before the checkpoint are not read into memory");
    assert_eq!(summary(&prog, &again), want, "it is the world that was, its history read from the store");
    // Carla is forgotten, from her window, which comes back as the person she is: the events before the checkpoint that
    // hold her values are cleared where they are.
    assert!(again.call("forget_me", "carla", Vec::new(), Some(carla.clone())).ok());
    let history = again.history().expect("the history reads");
    let held = |event: &skelpy_core::log::event::Event| {
        let shown = event_value(event).show();
        shown.contains("carla ")
    };
    if let Some(event) = history.iter().find(|event| held(event)) {
        panic!("an event holds carla's values: {}", event_value(event).show());
    }
    assert!(again.root().forgotten.contains(&carla.key()));
    assert!(!subjects(&path).contains(&carla.key()), "her key is deleted");
    // And in the store itself: no frame holds a value sealed with her key, before the checkpoint or after it.
    let (_, opened) =
        skelpy_runtime::log::store::Store::open(&path, skelpy_runtime::log::store::Reading::Look).expect("it reads");
    let sealed_hers =
        |value: &Value| value.any(&|item| matches!(item, Value::Locked(locked) if locked.subject == carla));
    assert!(!opened.frames.iter().any(sealed_hers), "no frame holds a value sealed with carla's key");
    let after = summary(&prog, &again);
    drop(again);
    let third = World::open(&prog, &path, Ids::Seeded(9)).expect("opens again");
    assert_eq!(summary(&prog, &third), after, "the store holds the forget");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_window_that_comes_back_from_before_the_checkpoint_a_world_opened_from_is_sent_its_screen_whole() {
    let base = std::env::temp_dir().join(format!("skelpy-reconnect-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let view = "<skelpy setup screen home>\n  import app { n }\n</skelpy>\n\n<template>\n  <p>{n}</p>\n</template>\n";
    std::fs::write(base.join("Home.skyview"), view).expect("the view");
    std::fs::write(base.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("the package");
    let prog = compiled("export shared n = 0\n\neffect bump() {\n  allow anyone\n  n <- n + 1\n}\n", &base);
    let mut world = World::open(&prog, &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.checkpoint_every(3);
    for _ in 0..10 {
        assert!(world.call("bump", "bruno", Vec::new(), None).ok());
    }
    drop(world);
    let mut again = World::open(&prog, &path, Ids::Seeded(3)).expect("opens from its checkpoint");
    again.logs.echo = false;
    assert!(again.log().len() < 10, "it opened from a checkpoint");
    let kind = |sent: &Value| match sent {
        Value::Rec(rec) => rec.get("k").map(Value::show),
        _ => None,
    };
    let sent = again.reconnect("anna", 1).expect("it is sent");
    assert_eq!(kind(&sent).as_deref(), Some("snap"), "what changed since is not all there");
    // From where its events are in memory, it is sent what changed.
    assert!(again.call("bump", "bruno", Vec::new(), None).ok());
    let seq = again.log().last().map_or(0, |event| event.seq);
    let sent = again.reconnect("anna", seq - 1).expect("it is sent");
    assert_eq!(kind(&sent).as_deref(), Some("patch"));
    let _ = std::fs::remove_dir_all(&base);
}

// A wall clock of its own for each test that moves it, as the tests run at once.
macro_rules! wall_clock {
    ($time:ident, $read:ident, $start:expr) => {
        static $time: std::sync::atomic::AtomicI64 = std::sync::atomic::AtomicI64::new($start);
        fn $read() -> i64 {
            $time.load(std::sync::atomic::Ordering::Relaxed)
        }
    };
}

wall_clock!(KEPT, kept_now, 1_700_000_000_000);
wall_clock!(CLOSING, closing_now, 1_700_000_000_000);
wall_clock!(DAILY, daily_now, 1_700_006_400_000);

#[test]
fn a_server_wakes_at_the_end_of_the_day_a_value_is_kept_until_and_clears_it() {
    let base = std::env::temp_dir().join(format!("skelpy-kept-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(
        "purpose help \"Helping a person\"
record Note {
  id: Id
  owner: Id
  personal text of owner: Text keep 1.day for help
}
shared notes: List[Note] = []
effect write(personal text of caller: Text) for help {
  allow anyone
  notes[caller] <- Note { id: caller, owner: caller, text: text }
}
",
        &base,
    );
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    world.start_clock(kept_now);
    // A program with no job of the clock: nothing is due but the end of the day the note is kept until.
    assert_eq!(world.next_due(), None);
    let anna = world.session("anna", None);
    assert!(world.call("write", "anna", vec![Value::text("anna's note")], None).ok());
    let day = world.next_due().expect("the end of the day the note is kept until");
    assert!(day > kept_now());
    assert!(subjects(&path).iter().any(|subject| *subject == format!("{}@{day}", anna.key())));
    // The clock reaches it: the note is cleared, the key of its day deleted, and nothing is due any more.
    KEPT.store(day, std::sync::atomic::Ordering::Relaxed);
    world.tick().expect("the clock moves");
    let note = world.read("notes").and_then(|notes| notes.items().first().cloned()).expect("the note's row");
    assert_eq!(note.field("text"), Some(&Value::Forgotten));
    // The argument of the call, which the parameter does not keep for a time, is sealed with anna's own key, which stays.
    assert_eq!(subjects(&path), vec![anna.key()]);
    assert_eq!(world.next_due(), None);
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_server_wakes_to_clear_the_rows_of_an_organisation_taken_away() {
    let base = std::env::temp_dir().join(format!("skelpy-closing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(
        "record Org {
  id: Id
  name: Text
}
record Member {
  id: Id
  person: Id
}
record Task {
  id: Id
  title: Text
}
shared orgs: List[Org] = []
shared members: List[Member] = []
shared tasks: List[Task] = []
tenant Org members Member
effect open_org(name: Text) -> Id outside tenant {
  allow anyone
  let id = Id.new()
  orgs[id] <- Org { id: id, name: name }
  id
}
effect add(title: Text) {
  allow anyone
  let id = Id.new()
  tasks[id] <- Task { id: id, title: title }
}
effect close_org() locks orgs {
  allow anyone
  drop orgs[tenant]
}
",
        &base,
    );
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    world.start_clock(closing_now);
    // On starting, the clock wakes at once to find the organisations already taken away, and then sleeps.
    assert_eq!(world.next_due(), Some(closing_now()));
    world.tick().expect("the clock moves");
    assert_eq!(world.next_due(), None);
    let outcome = world.operator_call("open_org", vec![Value::text("acme")], None, None, None);
    let skelpy_runtime::world::Outcome::Done(org) = outcome else { panic!("{outcome:?}") };
    for n in 0..3 {
        assert!(world.operator_call("add", vec![Value::text(format!("task {n}"))], Some(&org), None, None).ok());
    }
    assert_eq!(world.read("tasks").map(|tasks| tasks.items().len()), Some(3));
    assert!(world.operator_call("close_org", Vec::new(), Some(&org), None, None).ok());
    // Its rows are cleared when the clock wakes, at once, with no job of the program to wake it: at the world's time,
    // which the calls moved on from the wall clock's by a millisecond each.
    assert!(world.next_due().is_some_and(|due| due <= closing_now() + 10), "{:?}", world.next_due());
    world.tick().expect("the clock moves");
    assert_eq!(world.read("tasks").map(|tasks| tasks.items().len()), Some(0));
    world.tick().expect("the clock moves");
    assert_eq!(world.next_due(), None);
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_job_at_a_time_of_day_that_a_server_missed_more_than_once_runs_once_when_it_wakes() {
    let base = std::env::temp_dir().join(format!("skelpy-daily-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(
        "shared runs = 0
effect tidy() {
  allow caller == clock
  runs <- runs + 1
}
every 1.day at \"03:00\" { tidy() }
",
        &base,
    );
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    // 15 November 2023, 00:00 UTC: the job is due at 03:00.
    world.start_clock(daily_now);
    world.tick().expect("the clock moves");
    assert_eq!(world.read("runs"), Some(&Value::Int(0)));
    // The machine sleeps three days and wakes at 05:00: the job runs once, now, and then at 03:00 the next day.
    let day = 86_400_000;
    DAILY.store(daily_now() + 3 * day + 5 * 3_600_000, std::sync::atomic::Ordering::Relaxed);
    world.tick().expect("the clock moves");
    assert_eq!(world.read("runs"), Some(&Value::Int(1)));
    let next = world.next_due().expect("the next run");
    assert_eq!(next, daily_now() + day - 2 * 3_600_000);
    // The server stops, and starts again three days later at 05:00: the job runs once.
    drop(world);
    DAILY.store(daily_now() + 3 * day, std::sync::atomic::Ordering::Relaxed);
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    world.logs.echo = false;
    world.start_clock(daily_now);
    world.tick().expect("the clock moves");
    assert_eq!(world.read("runs"), Some(&Value::Int(2)));
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_value_is_never_written_deeper_than_a_log_reads_it() {
    // On a thread of the stack a server's world has.
    std::thread::Builder::new()
        .stack_size(skelpy_runtime::THREAD_STACK)
        .spawn(deepest)
        .expect("a thread")
        .join()
        .expect("it runs");
}

fn deepest() {
    let base = std::env::temp_dir().join(format!("skelpy-deep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(
        "record Node {
  id: Id
  next: Option[Node]
}
shared head: Option[Node] = none
effect push() {
  allow anyone
  head <- some(Node { id: Id.new(), next: head })
}
effect keep(node: Option[Node]) {
  allow anyone
  head <- node
}
",
        &base,
    );
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    // Each push nests the list two deeper: it is written until it would be deeper than a value may be, and then not.
    let mut pushed = 0;
    while world.call("push", "anna", Vec::new(), None).ok() {
        pushed += 1;
        assert!(pushed < 1000, "a value deeper than any log reads was written");
    }
    let limit = skelpy_core::value::codec::VALUE_DEPTH;
    let head = world.read("head").cloned().expect("the list");
    assert!(!head.deeper_than(limit) && head.deeper_than(limit - 4), "{pushed} pushes");
    // A call whose argument is deeper than a value may be is refused before it runs.
    let mut deep = head.clone();
    for _ in 0..4 {
        deep = Value::Some(std::sync::Arc::new(Value::Rec(skelpy_core::value::Rec::new(
            vec![("id".into(), Value::Id([1; 16])), ("next".into(), deep)],
            Some(("Node".into(), 1)),
        ))));
    }
    assert!(!world.call("keep", "anna", vec![deep], None).ok());
    // The log opens again with all it holds.
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    assert_eq!(again.read("head"), Some(&head));
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

wall_clock!(WAITS, waits_now, 1_700_000_000_000);

#[test]
fn a_call_that_waits_a_second_is_refused_as_busy_though_nothing_it_waits_for_is_given_back() {
    let base = std::env::temp_dir().join(format!("skelpy-waits-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let prog = compiled(
        "shared count = 0
effect add() {
  allow anyone
  count <- count + 1
}
",
        &base,
    );
    let mut world = World::new(prog, Ids::Seeded(7));
    world.logs.echo = false;
    world.start_clock(waits_now);
    world.session("anna", None);
    world.session("bruno", None);
    // Anna's call holds what it took until its answer is sent; Bruno's waits behind it.
    let (first, _kept) = world.window_call("add", "anna", Vec::new(), Some("a1"));
    assert!(first.ok());
    let (second, _) = world.window_call("add", "bruno", Vec::new(), Some("b1"));
    assert_eq!(second, skelpy_runtime::world::Outcome::Waiting);
    // The clock wakes when it has waited a second, and it is refused then, though Anna's call never gives back.
    let due = world.next_due().expect("the end of the wait");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    WAITS.store(due.max(waits_now()), std::sync::atomic::Ordering::Relaxed);
    world.tick().expect("the clock moves");
    let woken = world.take_woken();
    assert_eq!(woken.len(), 1);
    assert_eq!((&*woken[0].window, woken[0].id.as_str()), ("bruno", "b1"));
    assert_eq!(woken[0].outcome, skelpy_runtime::world::Outcome::Failed("busy".into()));
    assert_eq!(world.next_due(), None);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_world_on_its_store_lets_go_of_the_events_a_checkpoint_stands_for_and_reads_them_from_the_store() {
    let base = std::env::temp_dir().join(format!("skelpy-rebase-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = notes();
    let mut world = World::open(&prog, &path, Ids::Seeded(11)).expect("made");
    let mut memory = World::new(prog.clone(), Ids::Seeded(11));
    world.logs.echo = false;
    memory.logs.echo = false;
    world.checkpoint_every(1);
    world.keep_events(5);
    for each in [&mut world, &mut memory] {
        each.session("carla", None);
        each.session("dario", None);
    }
    let mut first = None;
    for n in 0..30 {
        for who in ["carla", "dario"] {
            let id = format!("{who}{n}");
            let args = vec![Value::text(format!("{who} {n}").as_str())];
            let (on_disk, kept) = world.window_call("keep", who, args.clone(), Some(&id));
            world.unlock(kept);
            let (in_memory, kept) = memory.window_call("keep", who, args, Some(&id));
            memory.unlock(kept);
            assert_eq!(on_disk, in_memory);
            first.get_or_insert(on_disk);
        }
    }
    // It holds in memory only the last events, and is the world that holds them all.
    assert!(world.log().len() < 30, "{} events in memory", world.log().len());
    assert_eq!(world.history().expect("the history").len(), 60);
    assert_eq!(summary(&prog, &world), summary(&prog, &memory));
    // A call made again, whose event the world let go of, is answered from the store, and not run again.
    let seq = world.seq();
    let (again, _) = world.window_call("keep", "carla", vec![Value::text("carla 0")], Some("carla0"));
    assert_eq!(Some(again), first);
    assert_eq!(world.seq(), seq);
    // A forget clears the person from the events in memory and from those on the store alone.
    assert!(world.call("forget_me", "carla", Vec::new(), None).ok());
    assert!(memory.call("forget_me", "carla", Vec::new(), None).ok());
    assert_eq!(summary(&prog, &world), summary(&prog, &memory));
    let restarted = world.restarted();
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(11)).expect("opens again");
    assert_eq!(summary(&prog, &again), summary(&prog, &restarted));
    assert_eq!(summary(&prog, &again), summary(&prog, &memory));
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_id_of_a_call_is_kept_thirty_days_and_then_let_go_of() {
    let base = std::env::temp_dir().join(format!("skelpy-answered-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let prog = compiled(
        "shared count = 0
effect add() {
  allow anyone
  count <- count + 1
}
",
        &base,
    );
    let mut world = World::new(prog, Ids::Seeded(3));
    world.logs.echo = false;
    world.session("anna", None);
    let call = |world: &mut World, id: &str| {
        let (outcome, kept) = world.window_call("add", "anna", Vec::new(), Some(id));
        world.unlock(kept);
        outcome
    };
    assert!(call(&mut world, "a1").ok());
    let day = 86_400_000;
    // Sent again within thirty days, it is answered and not run again, also once the answers in memory are gone.
    world.advance(29 * day).expect("the clock moves");
    for n in 0..10_001 {
        assert!(call(&mut world, &format!("b{n}")).ok());
    }
    assert!(call(&mut world, "a1").ok());
    assert_eq!(world.read("count"), Some(&Value::Int(10_002)));
    // After thirty days the id is let go of, and the same id is a new call.
    world.advance(2 * day).expect("the clock moves");
    assert!(call(&mut world, "c1").ok());
    assert!(call(&mut world, "a1").ok());
    assert_eq!(world.read("count"), Some(&Value::Int(10_004)));
    let _ = std::fs::remove_dir_all(&base);
}
