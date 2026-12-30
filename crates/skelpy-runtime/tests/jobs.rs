//! What the clock runs that asks another system (docs/design/outside.md, "What the clock runs again"): a job of
//! `after`, a run of `every`, and a message that a system did not answer run again later, and never when that would post
//! twice what was posted; a post is known by its place in what makes it; and as many of them ask one system at once as
//! it is asked, the others as soon as one ends.

use skelpy_core::bounds::JOBS_ASKING_A_SERVICE;
use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_core::value::json::Json;
use skelpy_runtime::outside::{Again, Answer, Ask, Asked, Fault};
use skelpy_runtime::world::{Ids, Outcome, World};
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const START: i64 = 1_766_488_320_000;

// The wall clock of this test's thread.
thread_local! {
    static WALL: Cell<i64> = const { Cell::new(START) };
}

fn wall() -> i64 {
    WALL.get()
}

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0;
    Arc::new(prog.unwrap_or_else(|why| panic!("it compiles: {why:?}")))
}

// A folder of a test, gone when the test ends.
struct Folder(PathBuf);

impl Folder {
    fn new(what: &str) -> Folder {
        let base = std::env::temp_dir().join(format!("skelpy-jobs-{what}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).expect("a folder");
        Folder(base)
    }

    fn log(&self) -> PathBuf {
        self.0.join("app.log")
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// Two services that are reached, and not stand-ins, so what asks them waits off the world: nothing listens at their
// addresses, and the tests answer each ask themselves. One knows a post by its key, and the other does not.
const SERVICES: &str = r#"secret plain = http("http://127.0.0.1:9", env("PATH")) keeps nothing
secret keyed = http("http://127.0.0.1:9", env("PATH")) keeps nothing once by "Idempotency-Key"
shared done: List[Text] = []
shared held = 0
effect hold() locks held {
  allow anyone
  held <- held + 1
}
"#;

// A server on a log, whose clock runs, of the services and what a test adds.
fn served(more: &str, log: &Path) -> World {
    let prog = compiled(&format!("{SERVICES}{more}"));
    let mut world = World::open(&prog, log, Ids::Seeded(4)).unwrap_or_else(|why| panic!("{why:?}"));
    world.logs.echo = false;
    world.ask_off_world();
    world.start_clock(wall);
    world.session("anna", None);
    world
}

fn call(world: &mut World, effect: &str, args: Vec<Value>) {
    let outcome = world.call(effect, "anna", args, None);
    assert!(outcome.ok(), "{effect}: {outcome:?} {:?}", world.logs.lines);
}

// The clock moved on, and what is due run: what it asks.
fn pass(world: &mut World, ms: i64) -> Vec<(u64, Ask)> {
    WALL.set(WALL.get() + ms);
    world.tick().expect("the clock moves");
    world.take_asks()
}

// The one ask there is: its ticket, and what it asks.
fn one(asks: Vec<(u64, Ask)>) -> (u64, Asked) {
    let count = asks.len();
    let Ok([(ticket, Ask::Answer { asked, .. })]) = <[(u64, Ask); 1]>::try_from(asks) else {
        panic!("{count} asks, or not of a service")
    };
    (ticket, asked)
}

fn text(answer: &str) -> Answer {
    Answer::Text(answer.into())
}

fn done(world: &World) -> Vec<String> {
    match world.read("done") {
        Some(Value::List(items)) => items.iter().map(|item| item.show().trim_matches('"').to_string()).collect(),
        other => panic!("done is {other:?}"),
    }
}

fn refusals(world: &World) -> Vec<String> {
    let refused = world.log().iter().filter_map(|event| event.result.field("refused").map(|why| (&event.name, why)));
    refused.map(|(name, why)| format!("{name}: {}", why.show())).collect()
}

const READS: &str = r#"effect ask_later() {
  allow anyone
  after 0.ms read()
}
effect read(plain: secret) locks done {
  allow caller == clock
  let said = plain.get("/state")
  done <- done + [said]
}
"#;

#[test]
fn a_job_whose_service_does_not_answer_runs_again_later_each_time_until_it_does() {
    let folder = Folder::new("later");
    let mut world = served(READS, &folder.log());
    call(&mut world, "ask_later", Vec::new());
    let mut asks = pass(&mut world, 1);
    for wait in [2000, 4000, 8000] {
        let (ticket, _) = one(asks);
        world.answered(ticket, Err(Fault::for_now("the service answered 503")));
        let last = world.logs.lines.last().cloned().unwrap_or_default();
        assert_eq!(last, format!("read could not run (unavailable), and runs again in {} s", wait / 1000));
        assert!(pass(&mut world, wait - 1).is_empty(), "it waits {wait} ms");
        asks = pass(&mut world, 1);
    }
    assert!(world.logs.lines.iter().any(|line| line == "read: plain: the service answered 503 (line 15)"));
    let (ticket, _) = one(asks);
    world.answered(ticket, Ok(text("on")));
    assert_eq!((done(&world), world.jobs_waiting(), refusals(&world)), (vec!["on".to_string()], 0, vec![]));
    // Started again, it does not run again.
    drop(world);
    let mut world = served(READS, &folder.log());
    assert!(pass(&mut world, 3_600_000).is_empty());
}

#[test]
fn what_waits_is_told_with_when_it_is_due_how_many_times_it_did_not_run_and_why() {
    let folder = Folder::new("told");
    let every = "every 1.day at \"03:00\" in \"Europe/Rome\" { read() }\n";
    let mut world = served(&format!("{READS}{every}"), &folder.log());
    let read = |world: &World, name: &str| {
        let Ok(Json::Object(fields)) = world.operator_read("status", &[]) else { panic!("a status") };
        fields.into_iter().find(|(field, _)| field == name).map(|(_, value)| value.line()).unwrap_or_default()
    };
    assert_eq!((read(&world, "waiting"), read(&world, "event")), ("0".into(), "0".into()));
    call(&mut world, "ask_later", Vec::new());
    let (ticket, _) = one(pass(&mut world, 1));
    assert_eq!(read(&world, "asking"), r#"{"plain":1}"#);
    world.answered(ticket, Err(Fault::for_now("the service answered 503")));
    assert_eq!((read(&world, "asking"), read(&world, "waiting")), ("{}".into(), "1".into()));
    assert_eq!(
        read(&world, "first"),
        r#"[{"effect":"read","sent_by":1,"due":"2025-12-23T11:12:02.001Z","tries":1,"why":"plain: the service answered 503 (line 15)"}]"#
    );
    assert_eq!(read(&world, "every"), r#"[{"job":"read at 03:00 in Europe/Rome","next":"2025-12-24T02:00:00.000Z"}]"#);
}

#[test]
fn a_job_a_service_refuses_for_good_is_written_refused_and_done() {
    let folder = Folder::new("good");
    let mut world = served(READS, &folder.log());
    call(&mut world, "ask_later", Vec::new());
    let (ticket, _) = one(pass(&mut world, 1));
    world.answered(ticket, Err(Fault::for_good("the service answered 404")));
    assert_eq!((world.jobs_waiting(), refusals(&world)), (0, vec!["read: unavailable".to_string()]));
    assert!(pass(&mut world, 3_600_000).is_empty());
}

const PAYS: &str = r#"effect pay_later(what: Text) {
  allow anyone
  if what == "keyed" { after 0.ms pay_keyed() } else { after 0.ms pay_plain() }
}
effect pay_keyed(keyed: secret, plain: secret) locks done {
  allow caller == clock
  let said = keyed.post("/charges", 5)
  let sure = plain.get("/state")
  done <- done + [said, sure]
}
effect pay_plain(plain: secret) locks done {
  allow caller == clock
  let said = plain.post("/charges", 5)
  let sure = plain.get("/state")
  done <- done + [said, sure]
}
"#;

#[test]
fn a_post_that_may_have_been_done_is_not_sent_again_without_a_key() {
    let folder = Folder::new("twice");
    let mut world = served(PAYS, &folder.log());
    let lost = Fault { why: "the service answered 500".into(), again: Again::Repeats };
    // One the service did not take is sent later; one it may have done is not; and neither is one before a read that
    // was not answered.
    call(&mut world, "pay_later", vec![Value::text("plain")]);
    let (ticket, _) = one(pass(&mut world, 1));
    world.answered(ticket, Err(Fault::for_now("the service answered 429")));
    let (ticket, _) = one(pass(&mut world, 2000));
    world.answered(ticket, Err(lost));
    let said = world.logs.lines.last().cloned().unwrap_or_default();
    let twice = "pay_plain could not run (unavailable), and is not run again, since what it posted may be posted twice";
    assert_eq!(said, twice);
    assert!(pass(&mut world, 60_000).is_empty());
    call(&mut world, "pay_later", vec![Value::text("plain")]);
    let (ticket, _) = one(pass(&mut world, 1));
    world.answered(ticket, Ok(text("paid")));
    let (ticket, _) = one(world.take_asks());
    world.answered(ticket, Err(Fault::for_now("the service answered 503")));
    assert_eq!(world.logs.lines.last().map(String::as_str), Some(twice));
    assert_eq!((world.jobs_waiting(), refusals(&world).len(), done(&world).len()), (0, 2, 0));
    assert!(pass(&mut world, 3_600_000).is_empty());
}

#[test]
fn a_post_known_by_its_key_is_sent_again_with_the_same_one_over_a_restart() {
    let folder = Folder::new("key");
    let mut world = served(PAYS, &folder.log());
    call(&mut world, "pay_later", vec![Value::text("keyed")]);
    let (ticket, first) = one(pass(&mut world, 1));
    let Asked::Post(path, _, key) = first else { panic!("a post") };
    assert_eq!((path.as_str(), key.len()), ("/charges", 32));
    world.answered(ticket, Err(Fault::for_now("the service answered 500")));
    let (ticket, again) = one(pass(&mut world, 2000));
    assert!(matches!(&again, Asked::Post(_, _, known) if *known == key), "{again:?} and not {key}");
    // What it posted is known, so the read after it may fail too.
    world.answered(ticket, Ok(text("paid")));
    let (ticket, _) = one(world.take_asks());
    world.answered(ticket, Err(Fault::for_now("the service answered 503")));
    assert_eq!(world.jobs_waiting(), 1);
    drop(world);
    let mut world = served(PAYS, &folder.log());
    let (ticket, again) = one(pass(&mut world, 1));
    assert!(matches!(&again, Asked::Post(_, _, known) if *known == key), "{again:?} and not {key}");
    world.answered(ticket, Ok(text("paid")));
    let (ticket, _) = one(world.take_asks());
    world.answered(ticket, Ok(text("sure")));
    assert_eq!(done(&world), ["paid", "sure"]);
    // Another job is another post.
    call(&mut world, "pay_later", vec![Value::text("keyed")]);
    let (_, other) = one(pass(&mut world, 1));
    assert!(matches!(&other, Asked::Post(_, _, known) if *known != key), "{other:?}");
}

#[test]
fn two_equal_posts_of_a_call_are_two_and_one_is_not_made_again_when_the_state_changed_meanwhile() {
    let more = r#"effect both(keyed: secret) locks done {
  allow anyone
  let one = keyed.post("/notes", held)
  let two = keyed.post("/notes", held)
  done <- done + [one, two]
}
"#;
    let folder = Folder::new("posts");
    let mut world = served(more, &folder.log());
    let (outcome, _) = world.window_call("both", "anna", Vec::new(), Some("c1"));
    assert_eq!(outcome, Outcome::Waiting);
    let (ticket, first) = one(world.take_asks());
    // What the call would post now is another value, and the first post was made.
    call(&mut world, "hold", Vec::new());
    world.answered(ticket, Ok(text("n1")));
    let (ticket, second) = one(world.take_asks());
    world.answered(ticket, Ok(text("n2")));
    assert_eq!(done(&world), ["n1", "n2"]);
    let (Asked::Post(_, _, first), Asked::Post(_, _, second)) = (first, second) else { panic!("posts") };
    assert_ne!(first, second);
}

#[test]
fn a_run_of_every_that_was_not_answered_runs_again_before_the_next_and_not_after_it() {
    let more = r#"effect read(plain: secret) locks done {
  allow caller == clock
  let said = plain.get("/state")
  done <- done + [said]
}
every 10.s { read() }
"#;
    let folder = Folder::new("every");
    let mut world = served(more, &folder.log());
    world.tick().expect("the clock moves");
    let busy = || Err(Fault::for_now("the service answered 503"));
    let (ticket, _) = one(pass(&mut world, 10_000));
    world.answered(ticket, busy());
    let (ticket, _) = one(pass(&mut world, 2000));
    world.answered(ticket, busy());
    let (ticket, _) = one(pass(&mut world, 4000));
    // Eight seconds more are after its next time, when it runs anyway.
    world.answered(ticket, busy());
    assert_eq!(
        world.logs.lines.last().map(String::as_str),
        Some("read could not run (unavailable), and is not run again")
    );
    assert!(pass(&mut world, 3999).is_empty());
    let (ticket, _) = one(pass(&mut world, 1));
    world.answered(ticket, Ok(text("on")));
    assert_eq!(done(&world), ["on"]);
    assert!(pass(&mut world, 9999).is_empty());
    assert_eq!(pass(&mut world, 1).len(), 1);
}

#[test]
fn a_day_s_run_that_was_not_answered_is_not_written_refused_and_runs_again_later() {
    let more = r#"effect read(plain: secret) locks done {
  allow caller == clock
  let said = plain.get("/state")
  done <- done + [said]
}
every 1.day at "09:00" in "Europe/Rome" { read() }
"#;
    let folder = Folder::new("daily");
    let mut world = served(more, &folder.log());
    world.tick().expect("the clock moves");
    let due = world.next_due().expect("the day's run");
    let (ticket, _) = one(pass(&mut world, due - wall()));
    world.answered(ticket, Err(Fault::for_now("the service answered 503")));
    assert_eq!(refusals(&world), Vec::<String>::new());
    let status = world.operator_read("status", &[]).expect("a status").line();
    let said = r#""tries":1,"why":"plain: the service answered 503 (line 11)"}]"#;
    assert!(
        status.contains(r#""every":[{"job":"read at 09:00 in Europe/Rome","next":"#) && status.contains(said),
        "{status}"
    );
    // A server started again does the day's run, which the log does not say was made.
    drop(world);
    let mut world = served(more, &folder.log());
    let (ticket, _) = one(pass(&mut world, 60_000));
    world.answered(ticket, Ok(text("on")));
    assert_eq!(done(&world), ["on"]);
    drop(world);
    let mut world = served(more, &folder.log());
    assert!(pass(&mut world, 60_000).is_empty());
}

#[test]
fn as_many_jobs_ask_a_service_at_once_as_it_is_asked_and_the_next_begins_as_one_ends() {
    let more = r#"effect many(n: Int) {
  allow anyone
  for i in 0..n limit 100 { after 0.ms read(i) }
}
effect read(plain: secret, i: Int) locks done {
  allow caller == clock
  let said = plain.get("/state/{i}")
  done <- done + [said]
}
effect other_later() {
  allow anyone
  after 0.ms other()
}
effect other(keyed: secret) locks done {
  allow caller == clock
  let said = keyed.get("/state")
  done <- done + [said]
}
"#;
    let folder = Folder::new("slots");
    let mut world = served(more, &folder.log());
    let many = i64::try_from(JOBS_ASKING_A_SERVICE).expect("a few") + 5;
    call(&mut world, "many", vec![Value::Int(many)]);
    call(&mut world, "other_later", Vec::new());
    let asks = pass(&mut world, 1);
    // A service that is asked as much as it is holds no job of another.
    assert_eq!(asks.len(), JOBS_ASKING_A_SERVICE + 1);
    assert!(!world.logs.lines.iter().any(|line| line.contains("could not run")), "{:?}", world.logs.lines);
    let mut answered = 0;
    let mut waiting: std::collections::VecDeque<u64> = asks.into_iter().map(|(ticket, _)| ticket).collect();
    while let Some(ticket) = waiting.pop_front() {
        world.answered(ticket, Ok(text("on")));
        answered += 1;
        // The clock is due at once while a job waits for its turn, and no time passes.
        if world.jobs_waiting() > waiting.len() {
            assert!(world.next_due().is_some_and(|due| due <= wall()), "the next job begins as this one ends");
        }
        waiting.extend(pass(&mut world, 0).into_iter().map(|(ticket, _)| ticket));
        assert!(waiting.len() <= JOBS_ASKING_A_SERVICE + 1);
    }
    assert_eq!((answered, world.jobs_waiting()), (many + 1, 0));
}

#[test]
fn a_job_behind_a_held_lock_runs_as_soon_as_it_is_given_back() {
    let more = r"effect hold_later() {
  allow anyone
  after 0.ms take()
}
effect take() locks held {
  allow caller == clock
  held <- held + 10
}
";
    let folder = Folder::new("lock");
    let mut world = served(more, &folder.log());
    call(&mut world, "hold_later", Vec::new());
    let (outcome, kept) = world.window_call("hold", "anna", Vec::new(), Some("c1"));
    assert!(outcome.ok());
    // It waits as long as that takes, and is not refused as a window's call is.
    assert!(pass(&mut world, 60_000).is_empty());
    assert_eq!((world.read("held"), world.jobs_waiting()), (Some(&Value::Int(1)), 1));
    world.unlock(kept);
    assert_eq!((world.read("held"), world.jobs_waiting()), (Some(&Value::Int(11)), 0));
}

const SHIPS: &str = r#"effect order(id: Text) {
  allow anyone
  after 0.ms ship(id) key id else unshipped(id)
}
effect ship(plain: secret, id: Text) locks done {
  allow caller == clock
  let said = plain.post("/parcels", id)
  done <- done + [said]
}
effect unshipped(id: Text) locks done {
  allow caller == clock
  done <- done + ["not " + id]
}
"#;

#[test]
fn a_message_whose_effect_asks_waits_for_the_answer_and_is_taken_once() {
    let folder = Folder::new("message");
    let mut world = served(SHIPS, &folder.log());
    call(&mut world, "order", vec![Value::text("a")]);
    let (ticket, asked) = one(world.take_asks());
    assert!(matches!(asked, Asked::Post(..)));
    // Sent again while it waits, it is the same message.
    call(&mut world, "order", vec![Value::text("a")]);
    assert!(pass(&mut world, 60_000).is_empty());
    world.answered(ticket, Ok(text("p1")));
    assert_eq!(done(&world), ["p1"]);
    call(&mut world, "order", vec![Value::text("a")]);
    assert!(pass(&mut world, 3_600_000).is_empty());
    drop(world);
    let mut world = served(SHIPS, &folder.log());
    assert!(pass(&mut world, 1).is_empty());
    assert_eq!(done(&world), ["p1"]);
}

const PAIRS: &str = r#"effect pair(id: Text) {
  allow anyone
  after 0.ms weigh(id) key id else unweighed(id)
}
effect weigh(plain: secret, keyed: secret, id: Text) locks done {
  allow caller == clock
  let weight = plain.get("/weight/{id}")
  let price = keyed.get("/price/{id}")
  done <- done + ["{weight} {price}"]
}
effect unweighed(id: Text) locks done {
  allow caller == clock
  done <- done + ["not " + id]
}
"#;

// What a message's effect asks of two systems goes to both at once, and the message is taken again when both have
// answered, with what they did.
#[test]
fn a_message_whose_effect_asks_two_systems_is_taken_again_once_both_answered() {
    let folder = Folder::new("pair");
    let mut world = served(PAIRS, &folder.log());
    call(&mut world, "pair", vec![Value::text("a")]);
    let asks = world.take_asks();
    assert_eq!(asks.len(), 2, "both are asked at once");
    world.answered(asks[1].0, Ok(text("9")));
    assert!(pass(&mut world, 1000).is_empty(), "nothing is asked again");
    assert!(done(&world).is_empty(), "it waits for the other");
    world.answered(asks[0].0, Ok(text("40")));
    assert_eq!(done(&world), ["40 9"]);
    assert!(pass(&mut world, 3_600_000).is_empty());
    drop(world);
    let mut world = served(PAIRS, &folder.log());
    assert!(pass(&mut world, 1).is_empty());
    assert_eq!(done(&world), ["40 9"]);
}

#[test]
fn a_message_that_was_not_answered_runs_again_later_and_one_that_may_have_posted_goes_to_its_else() {
    let folder = Folder::new("else");
    let mut world = served(SHIPS, &folder.log());
    call(&mut world, "order", vec![Value::text("a")]);
    let (ticket, _) = one(world.take_asks());
    world.answered(ticket, Err(Fault::for_now("the service answered 429")));
    assert!(pass(&mut world, 1990).is_empty());
    let (ticket, _) = one(pass(&mut world, 20));
    world.answered(ticket, Err(Fault { why: "timeout".into(), again: Again::Repeats }));
    assert_eq!(done(&world), ["not a"]);
    let twice = "ship could not run (unavailable), and is not run again, since what it posted may be posted twice";
    assert!(world.logs.lines.iter().any(|line| line == twice), "{:?}", world.logs.lines);
    assert!(pass(&mut world, 3_600_000).is_empty());
    drop(world);
    let mut world = served(SHIPS, &folder.log());
    assert!(pass(&mut world, 1).is_empty(), "nor when the server starts again");
}

#[test]
fn an_else_behind_a_held_lock_runs_once_it_is_free_and_its_message_posts_nothing_again() {
    let folder = Folder::new("else-held");
    let more =
        SHIPS.replace("  done <- done + [\"not \" + id]\n", "  held <- held + 1\n  done <- done + [\"not \" + id]\n");
    let mut world = served(&more, &folder.log());
    call(&mut world, "order", vec![Value::text("a")]);
    let (ticket, _) = one(world.take_asks());
    let (outcome, kept) = world.window_call("hold", "anna", Vec::new(), Some("c1"));
    assert!(outcome.ok());
    world.answered(ticket, Err(Fault { why: "timeout".into(), again: Again::Repeats }));
    assert_eq!(done(&world), Vec::<String>::new());
    world.unlock(kept);
    assert!(pass(&mut world, 1).is_empty());
    assert_eq!(done(&world), ["not a"]);
}

#[test]
fn what_a_call_asks_is_its_own_while_another_waits_for_what_it_gives_back() {
    let more = r#"effect look(plain: secret) locks done {
  allow anyone
  let said = plain.get("/state")
  done <- done + [said]
}
"#;
    let folder = Folder::new("own");
    let mut world = served(more, &folder.log());
    world.session("bruno", None);
    let (outcome, kept) = world.window_call("hold", "anna", Vec::new(), Some("c1"));
    assert!(outcome.ok());
    let (outcome, _) = world.window_call("hold", "bruno", Vec::new(), Some("c2"));
    assert_eq!(outcome, Outcome::Waiting);
    // This one gives back what it holds as it asks, which lets the calls that wait look again.
    let (outcome, _) = world.window_call("look", "anna", Vec::new(), Some("c3"));
    assert_eq!(outcome, Outcome::Waiting);
    let (ticket, _) = one(world.take_asks());
    world.answered(ticket, Ok(text("on")));
    let woken = world.take_woken();
    assert_eq!(woken.iter().map(|one| (one.id.as_str(), one.outcome.ok())).collect::<Vec<_>>(), [("c3", true)]);
    world.unlock(kept);
    let woken = world.take_woken();
    assert_eq!(woken.iter().map(|one| (one.id.as_str(), one.outcome.ok())).collect::<Vec<_>>(), [("c2", true)]);
    assert_eq!((done(&world), world.read("held")), (vec!["on".to_string()], Some(&Value::Int(2))));
}
