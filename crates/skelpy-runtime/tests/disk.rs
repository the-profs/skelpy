//! A world on its store does what a world in memory does, and its store holds it: each program of the record of what
//! the first build does (conformance/spec/world.jsonl) replayed on a world opened on a store, held to the record as the
//! world in memory is, and then opened again from the store, which gives the world that the one in memory gives when
//! it starts again from its log: the same state, the same events, the same messages and jobs that wait, and the same
//! people forgotten; and looked at, as `check --log` reads it, the same.

mod common;

use skelpy_core::check::program::Program;
use skelpy_core::log::event::event_value;
use skelpy_core::value::Value;
use skelpy_runtime::disk::{Refusal, refuse, steps};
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
    keys.insert(&anna.key(), &[9u8; 32], 0).expect("put back");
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
fn a_world_opened_from_a_checkpoint_reads_the_events_before_it_from_the_store_and_forgotten_after_a_forget() {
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
    // hold her values are read from the store as forgotten, her key gone.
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
    // The store itself is as it was written: the frames that held her values hold them sealed with the key that went,
    // before the checkpoint and after it, and no forget writes them again.
    let (_, opened) =
        skelpy_runtime::log::store::Store::open(&path, skelpy_runtime::log::store::Reading::Look).expect("it reads");
    let sealed_hers =
        |value: &Value| value.any(&|item| matches!(item, Value::Locked(locked) if locked.subject == carla));
    assert_eq!(opened.frames.iter().filter(|frame| sealed_hers(frame)).count(), 40, "her frames are as written");
    let after = summary(&prog, &again);
    drop(again);
    let third = World::open(&prog, &path, Ids::Seeded(9)).expect("opens again");
    assert_eq!(summary(&prog, &third), after, "the store holds the forget");
    let history = third.history().expect("the history reads");
    assert!(!history.iter().any(held), "a world opened again reads none of carla's values");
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
    // What the event keeps of the call was sealed with the key of the day too, for the note holds the same text.
    assert_eq!(subjects(&path), Vec::<String>::new());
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
    assert!(head.depth() <= limit && head.depth() > limit - 4, "{pushed} pushes");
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

// The newest checkpoint of a log, by its size.
fn last_checkpoint(path: &std::path::Path) -> u64 {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(path.join("checkpoints"))
        .expect("the checkpoints")
        .map(|entry| entry.expect("an entry").path())
        .collect();
    files.sort();
    std::fs::metadata(files.last().expect("a checkpoint")).expect("its size").len()
}

// A window says which answers it heard, and the ids of those calls are let go of, since it does not send them again.
// A world then holds the ids of the calls whose answers are still on their way, where it held every call of thirty
// days: a checkpoint writes those alone, and a world opened again knows as many.
#[test]
fn the_id_of_a_call_is_let_go_of_once_its_window_heard_the_answer() {
    let base = std::env::temp_dir().join(format!("skelpy-heard-{}", std::process::id()));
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
    let call = |world: &mut World, who: &str, id: &str| {
        let (outcome, kept) = world.window_call("add", who, Vec::new(), Some(id));
        world.unlock(kept);
        outcome
    };
    let count = |world: &World| world.read("count").cloned();
    let opened = |name: &str| {
        let mut world = World::open(&prog, &base.join(name), Ids::Seeded(3)).expect("made");
        world.logs.echo = false;
        world.checkpoint_every(1);
        // Each is the same person in a world opened again.
        for (name, n) in [("anna", 1), ("bruno", 2)] {
            world.session(name, Some(Value::Id([n; 16])));
        }
        world
    };
    let mut world = opened("heard.sky.log");
    for id in ["a1", "a2", "a3"] {
        assert!(call(&mut world, "anna", id).ok());
    }
    assert!(call(&mut world, "bruno", "b1").ok());
    // What anna heard is let go of; what she did not, and what bruno made, is answered again and not run again.
    world.heard("anna", ["a1", "a2", "b1"]);
    assert!(call(&mut world, "anna", "a3").ok() && call(&mut world, "bruno", "b1").ok());
    assert_eq!(count(&world), Some(Value::Int(4)));
    // An id let go of is a new call, which is kept until it is heard in its turn.
    assert!(call(&mut world, "anna", "a1").ok());
    assert_eq!(count(&world), Some(Value::Int(5)));
    assert!(call(&mut world, "anna", "a1").ok());
    assert_eq!(count(&world), Some(Value::Int(5)));
    // A window that says an id no call of its person has changes nothing.
    world.heard("anna", ["never", ""]);
    world.heard("nobody", ["a3"]);
    assert!(call(&mut world, "anna", "a3").ok());
    assert_eq!(count(&world), Some(Value::Int(5)));
    // Opened again, it knows the calls that were not heard; and one heard before the checkpoint it opens from is a
    // new call. The calls after that checkpoint are read from their events, heard or not, since a server that stops
    // does not write what it was told last.
    for n in 0..40 {
        let id = format!("later{n}");
        assert!(call(&mut world, "bruno", &id).ok());
        world.heard("bruno", [id.as_str()]);
    }
    drop(world);
    let mut again = opened("heard.sky.log");
    assert!(call(&mut again, "anna", "a3").ok() && call(&mut again, "bruno", "b1").ok());
    assert_eq!(count(&again), Some(Value::Int(45)));
    assert!(call(&mut again, "anna", "a2").ok());
    assert_eq!(count(&again), Some(Value::Int(46)));
    // A window that connects again says what it heard last once more, and those are let go of then.
    assert!(call(&mut again, "bruno", "later39").ok());
    assert_eq!(count(&again), Some(Value::Int(46)));
    again.heard("bruno", ["later39"]);
    assert!(call(&mut again, "bruno", "later39").ok());
    assert_eq!(count(&again), Some(Value::Int(47)));
    drop(again);

    // Of a thousand calls, a checkpoint holds the ids of those not heard: one in a hundred of what it held.
    let sizes: Vec<u64> = [false, true]
        .into_iter()
        .map(|hears| {
            let name = if hears { "all.sky.log" } else { "none.sky.log" };
            let mut world = opened(name);
            for n in 0..1000 {
                let id = format!("window-of-anna-{n}");
                assert!(call(&mut world, "anna", &id).ok());
                if hears {
                    world.heard("anna", [id.as_str()]);
                }
            }
            drop(world);
            last_checkpoint(&base.join(name))
        })
        .collect();
    let (none, all) = (sizes[0], sizes[1]);
    assert!(all * 20 < none, "a checkpoint of {all} bytes with every answer heard, and of {none} with none");
    let _ = std::fs::remove_dir_all(&base);
}

// A program whose one call makes several rows, of one number each, so a flow sorted by it keeps the collection's order.
const LINES: &str = "record Line {
  id: Id
  n: Int
  body: Text
}
view Row(Line) {
  allow anyone
  id
  n
  body
}
shared lines: List[Line] = []
export flow by_n(lines) as Row limit 100 sort n
export flow recent(lines) as Row limit 5 from end sort n
effect make(bodies: List[Text]) {
  allow anyone
  for body in bodies limit 10 {
    let id = Id.new()
    lines[id] <- Line { id: id, n: 1, body: body }
  }
}
effect change(id: Id, body: Text) {
  allow anyone
  lines[id] <- Line { id: id, n: 1, body: body }
}
effect take_out(id: Id) {
  allow anyone
  drop lines[id]
}
";

const LINES_PAGE: &str = "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <main>
  <p s-for=\"r in app.by_n key r.id\">{r.body}</p>
  <p s-for=\"r in app.recent key r.id\">{r.body}</p>
  </main>
</template>
";

// What a world holds and shows of its lines: the bytes of the collection, and the bodies each flow's window shows.
fn lines_shown(world: &mut World) -> (Vec<u8>, Vec<String>, Vec<String>) {
    let lines = world.read("lines").expect("the lines");
    let bytes = skelpy_core::value::codec::encode(lines).expect("bytes");
    let snapshot = world.snapshot("anna", true).expect("the window");
    let bodies = |flow: &str| -> Vec<String> {
        let Some(Value::List(rows)) = snapshot.field("env").and_then(|env| env.field(flow)) else { panic!("{flow}") };
        rows.iter().map(|row| row.field("body").map(Value::show).unwrap_or_default()).collect()
    };
    (bytes, bodies("by_n"), bodies("recent"))
}

// The ids of the rows the last call made, in the order the collection holds them.
fn made_last(world: &World, count: usize) -> Vec<Value> {
    let Some(Value::List(lines)) = world.read("lines") else { panic!("the lines") };
    lines.iter().skip(lines.len() - count).map(|row| row.field("id").cloned().expect("an id")).collect()
}

#[test]
fn rows_one_commit_makes_come_back_after_a_restart_in_the_order_they_were_made_from_the_log_and_from_a_checkpoint() {
    let base = std::env::temp_dir().join(format!("skelpy-made-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    std::fs::write(base.join("Home.skyview"), LINES_PAGE).expect("the view");
    std::fs::write(base.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("the package");
    let prog = compiled(LINES, &base);
    let bodies = |round: usize| -> Value {
        Value::List((0..6).map(|n| Value::text(format!("line {round}.{n}").as_str())).collect())
    };
    for checkpoints in [false, true] {
        let path = base.join(format!("{checkpoints}.log"));
        let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("made");
        world.logs.echo = false;
        if checkpoints {
            world.checkpoint_every(1);
        }
        world.session("anna", None);
        let mut unordered = false;
        for round in 0..12 {
            assert!(world.call("make", "anna", vec![bodies(round)], None).ok());
            let made = made_last(&world, 6);
            let mut sorted = made.clone();
            sorted.sort_by(|a, b| match (a, b) {
                (Value::Id(a), Value::Id(b)) => a.cmp(b),
                _ => unreachable!(),
            });
            unordered |= sorted != made;
            // A row changed keeps its place, and one taken away leaves the others in theirs.
            if round % 3 == 1 {
                assert!(world.call("change", "anna", vec![made[2].clone(), Value::text("changed")], None).ok());
                assert!(world.call("take_out", "anna", vec![made[4].clone()], None).ok());
            }
        }
        assert!(unordered, "the identities of the rows of a commit are not all in the order the rows were made");
        let want = lines_shown(&mut world);
        assert_eq!(want.1.first().map(String::as_str), Some("line 0.0"), "{:?}", want.1);
        assert_eq!(want.2.last().map(String::as_str), Some("line 11.5"), "{:?}", want.2);
        let mut restarted = world.restarted();
        assert_eq!(lines_shown(&mut restarted), want, "started again from its log in memory");
        let total = world.seq();
        drop(world);
        let mut again = World::open(&prog, &path, Ids::Seeded(5)).expect("opens again");
        again.logs.echo = false;
        let read = usize::try_from(total).expect("a count");
        if checkpoints {
            assert!(again.log().len() < read, "it opened from a checkpoint and the events after it");
            assert!(!again.log().is_empty(), "commits that made several rows come after the checkpoint");
        } else {
            assert_eq!(again.log().len(), read, "it read every event");
        }
        assert_eq!(lines_shown(&mut again), want, "opened again from its store, checkpoints {checkpoints}");
        assert_eq!(summary(&prog, &again), summary(&prog, &restarted));
        drop(again);
    }
    let _ = std::fs::remove_dir_all(&base);
}

wall_clock!(DROPPING, dropping_now, 1_700_000_000_000);

const ORDERS: &str = "record Order {
  id: Id
  total: Int
}
record Line of Order {
  id: Id
  price: Int
}
shared orders: List[Order] = []
shared lines: List[Line] = []
effect open(price: Int) -> Id {
  allow anyone
  let o = Id.new()
  orders[o] <- Order { id: o, total: price }
  o
}
effect add_line(order: Id, price: Int) locks orders[order] {
  allow anyone
  let id = Id.new()
  lines[id] <- Line { id: id, price: price }
}
effect shut(order: Id) locks orders[order] {
  allow anyone
  drop orders[order]
}
";

// The store with its last frame cut in half, as a crash cuts a write that was never answered.
fn cut_last_frame(path: &std::path::Path) {
    let mut segments: Vec<std::path::PathBuf> = std::fs::read_dir(path.join("segments"))
        .expect("the segments")
        .map(|entry| entry.expect("a segment").path())
        .filter(|segment| segment.extension().is_some_and(|ext| ext == "seg"))
        .collect();
    segments.sort();
    let last = segments.last().expect("a segment");
    let bytes = std::fs::read(last).expect("the segment");
    let (mut at, mut start) = (12, 12);
    while let Some(length) = skelpy_core::log::frame::frame_length(&bytes, at) {
        start = at;
        at += 4 + length + 4;
    }
    std::fs::write(last, &bytes[..start + 6]).expect("the segment cut");
    // A checkpoint of the state after the cut is the log's no more.
    for checkpoint in std::fs::read_dir(path.join("checkpoints")).expect("the checkpoints") {
        std::fs::remove_file(checkpoint.expect("a checkpoint").path()).expect("a checkpoint taken away");
    }
}

#[test]
fn a_server_wakes_at_once_to_clear_the_rows_of_a_domain_whose_root_was_dropped_before_a_crash() {
    let base = std::env::temp_dir().join(format!("skelpy-dropping-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(ORDERS, &base);
    let lines = |world: &World| world.read("lines").map(|lines| lines.items().len());
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    world.start_clock(dropping_now);
    // On starting, the clock wakes at once to find the rows of roots already dropped, and then sleeps.
    assert_eq!(world.next_due(), Some(dropping_now()));
    world.tick().expect("the clock moves");
    assert_eq!(world.next_due(), None);
    let outcome = world.operator_call("open", vec![Value::Int(1)], None, None, None);
    let skelpy_runtime::world::Outcome::Done(order) = outcome else { panic!("{outcome:?}") };
    for price in 0..3 {
        assert!(world.operator_call("add_line", vec![order.clone(), Value::Int(price)], None, None, None).ok());
    }
    assert!(world.operator_call("shut", vec![order.clone()], None, None, None).ok());
    // The commit that dropped the order cleared its lines after it, and nothing is left to wake for.
    assert_eq!(lines(&world), Some(0));
    assert_eq!(world.next_due(), None);
    drop(world);
    // A crash cut the event that cleared them: the server that opens the log wakes at once, with no job of the program
    // to wake it, and clears them.
    cut_last_frame(&path);
    let mut again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    again.logs.echo = false;
    again.start_clock(dropping_now);
    assert_eq!(lines(&again), Some(3), "the lines of the order dropped are there");
    assert!(again.next_due().is_some_and(|due| due <= dropping_now() + 10), "{:?}", again.next_due());
    again.tick().expect("the clock moves");
    assert_eq!(lines(&again), Some(0));
    assert_eq!(again.next_due(), None);
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_copy_another_node_keeps_holds_the_rows_of_one_commit_in_the_order_they_were_made() {
    let base = std::env::temp_dir().join(format!("skelpy-copy-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    std::fs::write(base.join("Home.skyview"), LINES_PAGE).expect("the view");
    std::fs::write(base.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#)
        .expect("the package");
    let prog = compiled(LINES, &base);
    let names = vec!["a".to_string(), "b".to_string()];
    let node = |name: &str, seed: u32| {
        let placed = skelpy_runtime::cluster::Placed::new(&prog, name, &names).expect("placed");
        let mut world = World::on_node(prog.clone(), Ids::Seeded(seed), std::sync::Arc::new(placed), None, None);
        world.logs.echo = false;
        world.session("anna", None);
        world
    };
    let (mut a, mut b) = (node("a", 5), node("b", 6));
    let bodies = |round: usize| -> Value {
        Value::List((0..6).map(|n| Value::text(format!("line {round}.{n}").as_str())).collect())
    };
    for round in 0..8 {
        assert!(a.call("make", "anna", vec![bodies(round)], None).ok());
        if round % 3 == 1 {
            let made = made_last(&a, 6);
            assert!(a.call("change", "anna", vec![made[2].clone(), Value::text("changed")], None).ok());
            assert!(a.call("take_out", "anna", vec![made[4].clone()], None).ok());
        }
        // The first copy is whole, and each after it the rows its commits wrote.
        let copy = a.copy_for(b.copy_up_to("a")).expect("a copy");
        assert_eq!(copy.field("whole"), Some(&Value::Bool(round == 0)));
        assert_eq!(b.apply_copy("a", &copy), a.up_to());
        let (_, by_n, recent) = lines_shown(&mut b);
        let (_, want_by_n, want_recent) = lines_shown(&mut a);
        assert_eq!((by_n, recent), (want_by_n, want_recent), "after round {round}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

// A write the disk refuses, whose half it does not cut away either, leaves the log's end in doubt: nothing is appended
// after it, so it is the log read again that is written, and not the world whose write was refused.
#[test]
fn a_log_whose_end_a_refused_write_left_in_doubt_is_read_again_and_written_once_the_disk_takes_it() {
    let base = std::env::temp_dir().join(format!("skelpy-doubt-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder for the log");
    let prog = notes();
    let path = base.join("app.log");
    let opened = |before: Option<&mut World>| {
        let made = World::new(prog.clone(), Ids::Seeded(1));
        let world = match before.as_ref().map(|before| before.lock()) {
            Some(lock) => made.on_locked(&path, lock.expect("it holds the log")),
            None => made.on_log(&path, std::time::Duration::ZERO),
        };
        let mut world = world.expect("the log opens");
        world.logs.echo = false;
        world.hold_commits();
        if let Some(before) = before {
            world.carry_over(before);
        }
        world
    };
    let mut world = opened(None);
    refuse(Some(Refusal::From(1)));
    world.account("a device");
    assert!(world.write_held().is_err());
    // The disk takes what the log being read again asks of it, and is then full again.
    refuse(None);
    let mut next = opened(Some(&mut world));
    refuse(Some(Refusal::From(1)));
    next.account("another device");
    assert!(!next.to_read_again());
    assert!(!next.write_again());
    assert!(next.to_read_again(), "a half of what it wrote is at the end of the log");
    assert!(next.write_held().is_err());
    refuse(None);
    let mut last = opened(Some(&mut next));
    assert!(last.write_again());
    let person = last.account("another device");
    last.write_held().expect("the disk takes it");
    drop((world, next, last));
    assert_eq!(World::open(&prog, &path, Ids::Seeded(2)).expect("it opens").account("another device"), person);
    let _ = std::fs::remove_dir_all(&base);
}

// A kiln that fires pots, each of which cools by a message of its own, and is then glazed by another.
const KILN: &str = "shared cooled = 0
shared glazed = 0

effect fire(pots: Int) {
  allow anyone
  for pot in 0..pots limit 20 {
    let sent = Id.new()
    after 0.ms cool(pot) key sent else nothing
  }
}

effect cool(pot: Int) {
  allow caller == clock
  cooled <- cooled + 1
  let sent = Id.new()
  after 0.ms glaze(pot) key sent else nothing
}

effect glaze(pot: Int) {
  allow caller == clock
  glazed <- glazed + 1
}
";

// A message to an effect of the log is delivered with the turn that sent it, and what it commits is written with the
// turn: its commit comes after the one that sent it, in a log that never holds the later of two events without the
// earlier. So a kiln that fires twelve pots changes the disk as often as one that fires two, whether one call fires
// them all or each has a call of its own in the turn: one write, and one wait for it, for the firing, the pots that
// cool, and the pots that are glazed.
#[test]
fn the_messages_a_turn_sends_to_its_own_log_are_written_with_the_turn() {
    let mut changes = Vec::new();
    for (calls, pots) in [(1, 2), (1, 12), (2, 1), (12, 1)] {
        let base = std::env::temp_dir().join(format!("skelpy-kiln-{calls}-{pots}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("a folder");
        let path = base.join("app.sky.log");
        let prog = compiled(KILN, &base);
        let mut world = World::open(&prog, &path, Ids::Seeded(3)).expect("made");
        world.logs.echo = false;
        world.hold_commits();
        for _ in 0..calls {
            assert!(world.call("fire", "potter", vec![Value::Int(pots)], None).ok());
        }
        assert_eq!(world.read("cooled"), Some(&Value::Int(0)), "no pot cools before the turn ends");
        refuse(None);
        world.write_held().expect("the turn is written");
        changes.push(steps());
        let all = Value::Int(calls * pots);
        assert_eq!((world.read("cooled"), world.read("glazed")), (Some(&all), Some(&all)));
        drop(world);
        let again = World::open(&prog, &path, Ids::Seeded(3)).expect("it opens");
        assert_eq!((again.read("cooled"), again.read("glazed")), (Some(&all), Some(&all)), "it is all on the disk");
        drop(again);
        let _ = std::fs::remove_dir_all(&base);
    }
    assert_eq!(changes, [2, 2, 2, 2], "the changes of the disk, for pots fired by one call and by a call each");
}
