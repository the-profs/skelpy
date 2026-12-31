//! The clock of a server over its starts and stops: a job of `every` is first due a period after a server first has it,
//! runs once for the time a server was down, keeps its own periods whatever else runs its effect, and is not run again
//! and again when it stops with a mistake; a message whose effect stops with one is not lost; a key of a message is
//! remembered for a year, at the cost of its hash; and the time of the log is the clock's however many events a
//! millisecond holds.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::disk::{refuse, steps};
use skelpy_runtime::log::store::read_root;
use skelpy_runtime::world::{Ids, World};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const START: i64 = 1_766_488_320_000;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

// The wall clock of this test's thread.
thread_local! {
    static WALL: Cell<i64> = const { Cell::new(START) };
}

fn wall() -> i64 {
    WALL.get()
}

fn pass(ms: i64) {
    WALL.set(WALL.get() + ms);
}

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

fn folder(what: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-clock-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

// A server on a log, whose clock runs.
fn served(text: &str, log: &Path) -> World {
    let mut world = World::open(&compiled(text), log, Ids::Seeded(4)).unwrap_or_else(|why| panic!("{why:?}"));
    world.logs.echo = false;
    world.ask_off_world();
    world.start_clock(wall);
    world
}

fn int(world: &World, name: &str) -> i64 {
    match world.read(name) {
        Some(Value::Int(n)) => *n,
        other => panic!("{name} is {other:?}"),
    }
}

fn call(world: &mut World, effect: &str, args: Vec<Value>) {
    let outcome = world.call(effect, "anna", args, None);
    assert!(outcome.ok(), "{effect}: {outcome:?}");
}

const JOBS: &str = "shared fast = 0
shared slow = 0
shared weekly = 0
effect run(what: Text) {
  allow anyone
  if what == \"slow\" { slow <- slow + 1 } else { fast <- fast + 1 }
}
effect week() {
  allow caller == clock
  weekly <- weekly + 1
}
every 1.s { run(\"fast\") }
every 5.s { run(\"slow\") }
every 7.day { week() }
";

#[test]
fn a_job_of_every_is_first_due_a_period_after_a_server_first_has_it() {
    let base = folder("first");
    let log = base.join("app.log");
    let mut world = served(JOBS, &log);
    world.tick().expect("the clock moves");
    assert_eq!((int(&world, "fast"), int(&world, "slow"), int(&world, "weekly")), (0, 0, 0), "not since 2023");
    pass(1000);
    world.tick().expect("the clock moves");
    assert_eq!((int(&world, "fast"), int(&world, "slow")), (1, 0));
    drop(world);
    // Started again each day for a week, on a log that goes on, the job of a week runs at the end of it.
    for day in 1..=7 {
        pass(DAY);
        let mut world = served(JOBS, &log);
        call(&mut world, "run", vec![Value::text("fast")]);
        world.tick().expect("the clock moves");
        assert_eq!(int(&world, "weekly"), i64::from(day == 7), "day {day}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_server_down_for_hours_runs_a_job_once_and_keeps_its_period() {
    let base = folder("down");
    let log = base.join("app.log");
    let mut world = served(JOBS, &log);
    pass(5000);
    for _ in 0..3 {
        world.tick().expect("the clock moves");
    }
    let held = (int(&world, "fast"), int(&world, "slow"));
    assert_eq!(held, (1, 1), "the times that came while the clock did not look are one");
    drop(world);
    pass(3 * HOUR + 400);
    let mut world = served(JOBS, &log);
    world.tick().expect("the clock moves");
    assert_eq!((int(&world, "fast"), int(&world, "slow")), (2, 2));
    // The next of each is at its own period, from where it was.
    let due = world.next_due().expect("the next");
    assert_eq!((due - wall()).rem_euclid(1000), 600);
    pass(600);
    world.tick().expect("the clock moves");
    assert_eq!(int(&world, "fast"), 3);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn two_jobs_of_one_effect_keep_their_own_periods_over_restarts() {
    let base = folder("two");
    let log = base.join("app.log");
    drop(served(JOBS, &log));
    // A restart each second and a half, and a person who calls the same effect: the slow one still runs each five.
    for _ in 0..20 {
        pass(1500);
        let mut world = served(JOBS, &log);
        world.tick().expect("the clock moves");
        call(&mut world, "run", vec![Value::text("fast")]);
        world.checkpoint_every(7);
    }
    let world = served(JOBS, &log);
    let slow = int(&world, "slow");
    assert!((5..=6).contains(&slow), "thirty seconds, and it ran {slow} times");
    assert_eq!(int(&world, "fast"), 40, "the fast one ran once at each start");
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_job_whose_arguments_stop_with_a_mistake_is_tried_at_its_next_time_and_holds_nothing_up() {
    let base = folder("fault");
    let text = "shared n = 0
shared seen = 0
shared other = 0
effect tick(a: Int) {
  allow caller == clock
  seen <- seen + a
}
effect beat() {
  allow caller == clock
  other <- other + 1
}
every 1.s { tick(10 / n) }
every 1.day at \"03:00\" { tick(10 / n) }
every 1.s { beat() }
effect touch(a: Int) {
  allow anyone
  n <- n + a
}
";
    let mut world = served(text, &base.join("app.log"));
    pass(1000);
    world.tick().expect("the mistake is said, and the clock goes on");
    assert_eq!((int(&world, "seen"), int(&world, "other")), (0, 1));
    let said = |world: &World| world.logs.lines.iter().filter(|line| line.starts_with("tick every 1.s:")).count();
    assert_eq!(said(&world), 1, "{:?}", world.logs.lines);
    assert!(world.next_due().is_some_and(|due| due > wall()), "nothing is due at once again");
    world.tick().expect("the clock moves");
    assert_eq!(said(&world), 1);
    call(&mut world, "touch", vec![Value::Int(5)]);
    pass(1000);
    world.tick().expect("the clock moves");
    assert_eq!(int(&world, "seen"), 2);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_message_whose_allow_stops_with_a_mistake_goes_to_its_else_and_one_without_is_tried_again() {
    let base = folder("allow");
    let text = "shared n = 0
shared rate = 0
shared undone = 0
effect send(b: Int) {
  allow anyone
  after 0.ms work(b) key b else undo(b)
}
effect set(r: Int) {
  allow anyone
  rate <- r
}
effect work(a: Int) {
  allow caller == clock and 10 / rate > 0
  n <- n + a
}
effect undo(b: Int) {
  allow caller == clock and 10 / rate > 0 or undone == 0
  undone <- undone + b
}
";
    let log = base.join("app.log");
    let mut world = served(text, &log);
    call(&mut world, "send", vec![Value::Int(3)]);
    // Neither the effect nor its `else` could be asked: the message waits, and is said.
    assert_eq!((int(&world, "n"), int(&world, "undone")), (0, 0));
    assert_eq!(world.waiting().len(), 1, "it is not lost: {:?}", world.logs.lines);
    call(&mut world, "set", vec![Value::Int(2)]);
    pass(3000);
    world.tick().expect("the clock moves");
    assert_eq!((int(&world, "n"), world.waiting().len()), (3, 0));
    let _ = std::fs::remove_dir_all(&base);
}

const KILN: &str = "shared fired = 0
shared cooled = 0
shared glazed = 0
effect fire() {
  allow anyone
  fired <- fired + 1
}
effect cool() {
  allow caller == clock
  cooled <- cooled + 1
}
effect glaze() {
  allow caller == clock
  glazed <- glazed + 1
}
effect unload() {
  allow anyone
  after 0.ms cool()
  after 2.s glaze()
}
";

// A server that commits more events than a second has milliseconds keeps the clock's time: the events of one
// millisecond share it, so what is due at once runs at the next look at the clock, and what is due in two seconds runs
// two seconds later, and not as many milliseconds later as there were events.
#[test]
fn the_time_of_a_servers_log_is_its_clocks_however_many_events_a_millisecond_holds() {
    let base = folder("many");
    let mut world = served(KILN, &base.join("app.log"));
    let began = wall();
    for _ in 0..3000 {
        call(&mut world, "fire", Vec::new());
    }
    let times: Vec<i64> = world.history().expect("the log reads").iter().map(|event| event.time).collect();
    assert_eq!(times.len(), 3000);
    assert!(times.iter().all(|time| *time == began), "an event is of {:?}, and the clock says {began}", times.last());
    call(&mut world, "unload", Vec::new());
    assert!(world.next_due().is_some_and(|due| due <= wall()), "due {:?}, and it is {}", world.next_due(), wall());
    world.tick().expect("the clock moves");
    assert_eq!((int(&world, "cooled"), int(&world, "glazed")), (1, 0));
    pass(1999);
    world.tick().expect("the clock moves");
    assert_eq!(int(&world, "glazed"), 0, "a millisecond early");
    pass(1);
    world.tick().expect("the clock moves");
    assert_eq!(int(&world, "glazed"), 1);
    // A clock set back does not take the log back with it.
    pass(-500);
    call(&mut world, "fire", Vec::new());
    let last = world.history().expect("the log reads").last().map(|event| event.time);
    assert_eq!(last, Some(began + 2000));
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_log_whose_last_event_is_after_the_clock_says_so_when_the_server_starts() {
    let base = folder("ahead");
    let log = base.join("app.log");
    pass(3 * 365 * DAY);
    call(&mut served(JOBS, &log), "run", vec![Value::text("fast")]);
    pass(-3 * 365 * DAY);
    let world = served(JOBS, &log);
    let said: Vec<&String> =
        world.logs.lines.iter().filter(|line| line.contains("after this machine's clock")).collect();
    assert_eq!(said.len(), 1, "{:?}", world.logs.lines);
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_new_job_of_a_program_is_said_by_the_root_and_nothing_else_of_the_program_is() {
    let base = folder("said");
    let log = base.join("app.log");
    let first = "record Item {\n  id: Id\n  n: Int\n}\nshared items: List[Item] = []\nshared count = 0\neffect add() {\n  allow anyone\n  count <- count + 1\n}\n";
    call(&mut served(first, &log), "add", Vec::new());
    let root = || read_root(&log).expect("a root");
    let header = root().field("header").cloned();
    let next = first.replace("  n: Int\n", "  n: Int\n  city: Text\n")
        + "migrate Item 1 -> 2 (id: Id, n: Int) {\n  Item { id: id, n: n, city: \"\" }\n}\nevery 1.day { add() }\n";
    let world = served(&next.replace("allow anyone", "allow caller == clock"), &log);
    drop(world);
    assert_eq!(root().field("header").cloned(), header, "no event of the new version was written");
    let placed = root().field("every").and_then(|jobs| jobs.field("add every 86400000").cloned());
    assert!(matches!(placed, Some(Value::Int(at)) if (wall()..=wall() + 1).contains(&at)), "{placed:?}");
    // Started again, the root is as it is to be, and is not written.
    pass(HOUR);
    let mut world = World::open(&compiled(&next), &log, Ids::Seeded(4)).expect("it opens");
    refuse(None);
    world.start_clock(wall);
    assert_eq!(steps(), 0);
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_key_of_a_message_is_remembered_for_a_year_at_the_cost_of_its_hash() {
    let base = folder("messages");
    let log = base.join("app.log");
    let text = "shared mails = 0
shared undone = 0
effect order(id: Int, what: Text) {
  allow anyone
  after 0.ms mail(what) key id else undo()
}
effect mail(what: Text) {
  allow caller == clock
  mails <- mails + 1
}
effect undo() {
  allow caller == clock
  undone <- undone + 1
}
";
    let order = |world: &mut World, id: i64, what: &str| call(world, "order", vec![Value::Int(id), Value::text(what)]);
    let mut world = served(text, &log);
    world.checkpoint_every(1);
    for id in 0..2000 {
        order(&mut world, id, "a message of some length, as one that a person wrote is");
    }
    assert_eq!(int(&world, "mails"), 2000);
    drop(world);
    // What a checkpoint holds of each message is 37 bytes, where it held 160.
    let checkpoints = std::fs::read_dir(log.join("checkpoints")).expect("a folder");
    let sizes: Vec<u64> = checkpoints.map(|entry| entry.expect("an entry").metadata().expect("a file").len()).collect();
    let largest = sizes.into_iter().max().expect("a checkpoint");
    assert!(largest < 2000 * 40 + 2000, "{largest} bytes");
    // After a restart, the same message is not sent again, and another under its key goes to its `else`.
    pass(300 * DAY);
    let mut world = served(text, &log);
    order(&mut world, 7, "a message of some length, as one that a person wrote is");
    order(&mut world, 7, "another");
    order(&mut world, 7, "another");
    assert_eq!((int(&world, "mails"), int(&world, "undone")), (2000, 1));
    world.checkpoint_every(1);
    order(&mut world, 2001, "one more, for a checkpoint of now");
    drop(world);
    // A year after it was sent, the key is new; read from the first event on, the log says the same.
    pass(66 * DAY);
    let mut world = served(text, &log);
    order(&mut world, 9, "a message of some length, as one that a person wrote is");
    assert_eq!((int(&world, "mails"), int(&world, "undone")), (2002, 1));
    drop(world);
    for entry in std::fs::read_dir(log.join("checkpoints")).expect("a folder") {
        std::fs::remove_file(entry.expect("an entry").path()).expect("a removal");
    }
    let world = served(text, &log);
    assert_eq!((int(&world, "mails"), int(&world, "undone"), world.waiting().len()), (2002, 1, 0));
    let _ = std::fs::remove_dir_all(&base);
}
