//! An effect that asks another system and then writes (docs/design-limits.md rule 6, docs/reference.md "Models and
//! services"): a call run again with its answers keeps them while it waits behind another, and is never asked or
//! charged twice; a job of the clock is tried again; an answer that comes while the log is handed over commits only
//! once the log is held; what an event keeps of the answers is bounded and seals a person's fields; an effect that waits
//! is called only from where it can wait; and a call sent again while it waits is the same call.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::outside::Answer;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn resolved(text: &str) -> Result<Program, String> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.map_err(|why| format!("{why:?}"))
}

fn compiled(text: &str) -> Arc<Program> {
    Arc::new(resolved(text).expect("it compiles"))
}

fn folder(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-asks-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

fn segments(path: &Path) -> Vec<u8> {
    let entries = std::fs::read_dir(path.join("segments")).expect("segments");
    entries.flatten().flat_map(|entry| std::fs::read(entry.path()).expect("a segment")).collect()
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|window| window == text.as_bytes())
}

// A service that is reached (not a `memory://` stand-in), so a call that waits asks it off the world. Nothing listens
// at the address: the tests answer each ask themselves, through `answered`.
const ASKING: &str = "secret svc = http(\"http://127.0.0.1:9\", env(\"PATH\")) keeps nothing\nshared last = \"\"\nshared count = 0\n\neffect fetch(svc: secret) {\n  allow anyone\n  let said = svc.get(\"/slow\")\n  last <- said\n  count <- count + 10\n}\n\neffect quick() {\n  allow anyone\n  last <- \"quick\"\n  count <- count + 1\n}\n\neffect kick() {\n  allow anyone\n  after 0.ms job()\n}\n\neffect job(svc: secret) {\n  allow caller == clock\n  let said = svc.get(\"/job\")\n  last <- said\n}\n";

// A call that waited for its answer, run again while another window's call still holds what it needs of the queue,
// waits behind it: it keeps the answer it waited for, and does not ask the service a second time, nor is charged again.
#[test]
fn a_call_run_again_with_its_answer_behind_a_held_queue_keeps_the_answer_and_does_not_ask_again() {
    let mut world = World::new(compiled(ASKING), Ids::Seeded(1));
    world.logs.echo = false;
    world.session("anna", None);
    let (first, _) = world.window_call("fetch", "anna", Vec::new(), Some("c1"));
    assert!(matches!(first, Outcome::Waiting), "{first:?}");
    let asks = world.take_asks();
    assert_eq!(asks.len(), 1, "it asked the service once");
    // Another call commits and holds `last` and `count` until its answer is sent.
    let (quick, kept) = world.window_call("quick", "anna", Vec::new(), Some("c2"));
    assert!(quick.ok(), "{quick:?}");
    // The service answers while the queue is held: the call waits behind `quick`.
    world.answered(asks[0].0, Ok(Answer::Text("/slow".into())));
    // `quick`'s answer is sent: the queue lets the call run.
    world.unlock(kept);
    let again = world.take_asks();
    assert!(again.is_empty(), "the call asked the service again for what it was answered: {} asks", again.len());
    let woken = world.take_woken();
    assert!(woken.iter().any(|w| w.id == "c1" && w.outcome.ok()), "c1 is answered: {woken:?}");
    assert_eq!(world.read("last"), Some(&Value::text("/slow")));
}

// A job of `after` that waited for its answer and is run again while a window's call holds the queue waits behind it
// with its answer, and is tried again later when it cannot run, as the clock tries a busy job: it is not dropped from
// the jobs and written refused.
#[test]
fn a_job_run_again_with_its_answer_behind_a_held_queue_is_tried_again_and_not_dropped() {
    let mut world = World::new(compiled(ASKING), Ids::Seeded(1));
    world.logs.echo = false;
    world.ask_off_world();
    world.session("anna", None);
    assert!(world.call("kick", "anna", Vec::new(), None).ok());
    world.advance(1).expect("the clock moves");
    let asks = world.take_asks();
    assert_eq!(asks.len(), 1, "the job asked the service");
    assert_eq!(world.jobs_waiting(), 1, "the job waits for its answer");
    let (quick, kept) = world.window_call("quick", "anna", Vec::new(), Some("c2"));
    assert!(quick.ok(), "{quick:?}");
    world.answered(asks[0].0, Ok(Answer::Text("/job".into())));
    assert_eq!(world.jobs_waiting(), 1, "the job was dropped because the queue was held when its answer came");
    world.unlock(kept);
    world.advance(120_000).expect("the clock moves");
    for (ticket, _) in world.take_asks() {
        world.answered(ticket, Ok(Answer::Text("/job".into())));
    }
    assert_eq!(world.read("last"), Some(&Value::text("/job")), "the job ran in the end");
}

// A server that let go of its log for a new version commits nothing more. An answer that comes after the log was let go
// of is held, and the call it answers commits only once the log is taken back, so a window is never answered for a
// call the disk does not hold.
#[test]
fn an_answer_that_comes_after_the_log_was_let_go_of_commits_nothing_that_the_disk_does_not_hold() {
    let base = folder("handover");
    let path = base.join("app.sky.log");
    let prog = compiled(ASKING);
    let mut world = World::open(&prog, &path, Ids::Seeded(1)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    let (first, _) = world.window_call("fetch", "anna", Vec::new(), Some("c1"));
    assert!(matches!(first, Outcome::Waiting), "{first:?}");
    let asks = world.take_asks();
    // The new version asks the server to let go of its log; the service answers after.
    let lock = world.close_log().expect("the lock of its log");
    let before = world.seq();
    world.answered(asks[0].0, Ok(Answer::Text("/slow".into())));
    let woken = world.take_woken();
    let committed = world.seq() != before;
    // What the store holds as it stands.
    let read = World::reading(&prog, &path).expect("the store reads");
    let on_disk = read.history().expect("the history reads").iter().any(|event| event.name == "fetch");
    assert!(
        !committed || on_disk,
        "the call committed after the log was let go of and its window was told {:?}, but the store does not hold it",
        woken.iter().map(|w| (&w.id, &w.outcome)).collect::<Vec<_>>()
    );
    // And should the server take its log back, what it committed meanwhile is written then.
    world.reopen_log(&path, lock).expect("it takes the log back");
    assert!(world.call("quick", "anna", Vec::new(), None).ok());
    drop(world);
    let read = World::reading(&prog, &path).expect("the store reads");
    let names: Vec<String> = read.history().expect("the history reads").iter().map(|e| e.name.clone()).collect();
    assert!(!committed || names.iter().any(|n| n == "fetch"), "the store lost the call committed meanwhile: {names:?}");
    let _ = std::fs::remove_dir_all(&base);
}

// An effect that asks another system is called only from where it can wait: a window, `after` without a key, `every`.
// A statement `fetch(...)` in another effect is refused, and so is the same call as a value, `let r = fetch(...)`,
// with a gate that runs the effect around it.
#[test]
fn an_effect_that_waits_called_as_an_expression_does_not_compile() {
    let source = "secret helper = model(\"memory://helper\") keeps nothing\nsecret hook = env(\"HOOK\")\nshared last = \"\"\n\ngate pay secret hook key event: Text {\n  outer()\n}\n\neffect fetch(helper: secret, q: Text) -> Text {\n  allow anyone\n  let said = helper.ask(q)\n  said\n}\n\neffect outer() {\n  allow anyone\n  let r = fetch(\"x\")\n  last <- r\n}\n";
    let as_statement = source.replace("  let r = fetch(\"x\")\n  last <- r\n", "  fetch(\"x\")\n");
    assert!(resolved(&as_statement).is_err(), "the statement is refused, as the rule says");
    let found = resolved(source);
    assert!(
        found.is_err(),
        "an effect that waits, called as an expression inside another effect and from a gate, compiles"
    );
}

// An effect that writes and then calls, as a value, an effect that asks, does not compile either.
#[test]
fn an_ask_inside_an_effect_called_after_a_write_does_not_compile() {
    let source = "secret helper = model(\"memory://helper\") keeps nothing\nshared last = \"\"\n\neffect fetch(helper: secret, q: Text) -> Text {\n  allow anyone\n  helper.ask(q)\n}\n\neffect outer() {\n  allow anyone\n  last <- \"w\"\n  let r = fetch(\"x\")\n  last <- r\n}\n";
    assert!(resolved(source).is_err(), "outer writes and then, through fetch, asks");
}

// On a server, an effect that calls, as a value, an effect that asks a reached service: the nested ask waits off the
// world as the outer call, or does not compile; it is not lost, nor asked on the world's thread.
#[test]
fn a_nested_ask_of_a_window_call_waits_off_the_world_or_is_refused() {
    let source = "secret svc = http(\"http://127.0.0.1:9\", env(\"PATH\")) keeps nothing\nshared last = \"\"\n\neffect fetch(svc: secret) -> Text {\n  allow anyone\n  svc.get(\"/x\")\n}\n\neffect outer() {\n  allow anyone\n  let r = fetch()\n  last <- r\n}\n";
    let Ok(prog) = resolved(source) else { return };
    let mut world = World::new(Arc::new(prog), Ids::Seeded(1));
    world.logs.echo = false;
    world.session("anna", None);
    let (outcome, _) = world.window_call("outer", "anna", Vec::new(), Some("c1"));
    let asks = world.take_asks();
    assert!(
        matches!(outcome, Outcome::Waiting) && asks.len() == 1,
        "outer neither waits for its nested ask nor is refused at compile time: {outcome:?}, {} asks, log {:?}",
        asks.len(),
        world.logs.lines
    );
}

// A database's rows are kept in the event of the call that read them. A record read with a personal field holds a
// person's value: the event keeps it sealed with the person's key, as a row written is, and not in the clear.
#[test]
fn a_person_s_field_read_from_a_database_does_not_reach_the_log_in_the_clear() {
    let base = folder("personal-rows");
    let db = rusqlite::Connection::open(base.join("crm.db")).expect("a database");
    db.execute_batch(
        "create table customers (id blob primary key, email text not null);
         insert into customers values (x'00000000000000000000000000000001', 'anna.secret@example.org');",
    )
    .expect("rows");
    drop(db);
    let source = "purpose support \"Helping\"\n\nrecord Customer {\n  id: Id\n  personal email of id: Text for support\n}\n\nsecret crm = sqlite(\"crm.db\")\nshared n = 0\n\neffect count_them(crm: secret) {\n  allow anyone\n  let rows = crm.query[Customer](\"select id, email from customers\")\n  n <- rows.length()\n}\n";
    let prog = compiled(source);
    let path = base.join("app.sky.log");
    let mut world = World::open(&prog, &path, Ids::Seeded(1)).expect("made");
    world.logs.echo = false;
    world.outside.data_dir = base.clone();
    world.session("anna", None);
    let outcome = world.call("count_them", "anna", Vec::new(), None);
    assert!(outcome.ok(), "{outcome:?} {:?}", world.logs.lines);
    assert_eq!(world.read("n"), Some(&Value::Int(1)));
    let kept = world.log().last().map(|event| event.answers.show()).unwrap_or_default();
    drop(world);
    let bytes = segments(&path);
    assert!(
        !holds(&bytes, "anna.secret@example.org"),
        "a person's email read from a database is in the log in the clear; the event keeps: {kept}"
    );
    let _ = std::fs::remove_dir_all(&base);
}

// A call whose ask depends on the state asks again when the state changed while it waited, and its event keeps only the
// answer it used; the store replays the commit without asking anything.
#[test]
fn a_call_whose_state_changed_while_it_waited_asks_for_what_it_reads_now_and_replays_without_asking() {
    let source = "secret svc = http(\"http://127.0.0.1:9\", env(\"PATH\")) keeps nothing\nshared last = \"\"\nshared count = 0\n\neffect fetch(svc: secret) {\n  allow anyone\n  let said = svc.get(\"/p/{count}\")\n  last <- said\n}\n\neffect bump() {\n  allow anyone\n  count <- count + 1\n}\n";
    let base = folder("stale");
    let path = base.join("app.sky.log");
    let prog = compiled(source);
    let mut world = World::open(&prog, &path, Ids::Seeded(1)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    let (first, _) = world.window_call("fetch", "anna", Vec::new(), Some("c1"));
    assert!(matches!(first, Outcome::Waiting));
    let asks = world.take_asks();
    assert!(world.call("bump", "anna", Vec::new(), None).ok());
    world.answered(asks[0].0, Ok(Answer::Text("/p/0".into())));
    let again = world.take_asks();
    assert_eq!(again.len(), 1, "it asks for what the state says now");
    world.answered(again[0].0, Ok(Answer::Text("/p/1".into())));
    assert_eq!(world.read("last"), Some(&Value::text("/p/1")));
    let event = world.log().last().cloned().expect("an event");
    assert_eq!(event.name, "fetch");
    assert_eq!(event.answers.items().len(), 1, "only the answer used: {}", event.answers.show());
    drop(world);
    let mut back = World::open(&prog, &path, Ids::Seeded(1)).expect("opened again");
    back.logs.echo = false;
    assert_eq!(back.read("last"), Some(&Value::text("/p/1")));
    assert!(back.take_asks().is_empty(), "a replay asks nothing");
    let _ = std::fs::remove_dir_all(&base);
}

// What an event keeps of the answers is bounded by what the effect commits, also when the call writes no state and has
// an event all the same, as one that schedules a job, hands out an Id, is the clock's, or comes through a gate.
#[test]
fn what_an_event_keeps_of_the_answers_is_bounded_even_when_the_call_writes_no_state() {
    let source = "secret helper = model(\"memory://helper\") keeps nothing\nshared n = 0\n\neffect note(helper: secret, q: Text) commits 1.kib {\n  allow anyone\n  let said = helper.ask(q)\n  after 1.s later(said)\n}\n\neffect later(said: Text) {\n  allow caller == clock\n  n <- n + 1\n}\n";
    let mut world = World::new(compiled(source), Ids::Seeded(1));
    world.logs.echo = false;
    world.session("anna", None);
    let big = "x".repeat(8 * 1024);
    let outcome = world.call("note", "anna", vec![Value::text(big.as_str())], None);
    let kept = world
        .log()
        .iter()
        .rev()
        .find(|event| event.name == "note")
        .map_or(0, |event| skelpy_core::value::codec::size(&event.answers).unwrap_or(0));
    assert!(kept <= 1024, "the event of note keeps {kept} bytes of answers, above its 1 KiB commit ({outcome:?})");
}

// A window that lost its socket sends again the calls it was not answered, with the same ids. A call that waits for
// another system, sent again, joins the call already waiting and does not ask the system a second time: a `post` to a
// service is not safe to send twice, and a model is paid per ask.
#[test]
fn a_call_sent_again_with_its_id_while_it_waits_does_not_ask_a_second_time() {
    let mut world = World::new(compiled(ASKING), Ids::Seeded(1));
    world.logs.echo = false;
    world.session("anna", None);
    let (first, _) = world.window_call("fetch", "anna", Vec::new(), Some("c1"));
    assert!(matches!(first, Outcome::Waiting));
    let (second, _) = world.window_call("fetch", "anna", Vec::new(), Some("c1"));
    assert!(matches!(second, Outcome::Waiting), "{second:?}");
    let asks = world.take_asks();
    assert_eq!(asks.len(), 1, "the same call, by its id, asked the service {} times", asks.len());
}

// A harbour that asks two services for the sea and the wind, a third for what it reads of the first, and posts a note.
const HARBOUR: &str = r#"secret tide = http("http://127.0.0.1:9", env("PATH")) keeps nothing
secret wind = http("http://127.0.0.1:9", env("PATH")) keeps nothing
secret port = http("http://127.0.0.1:9", env("PATH")) keeps nothing
shared report = ""
shared notes = 0

effect sail(tide: secret, wind: secret) {
  allow anyone
  let level = tide.get("/level")
  let speed = wind.get("/speed")
  report <- "{level} {speed}"
}

effect dock(tide: secret, wind: secret, port: secret) {
  allow anyone
  let level = tide.get("/level")
  let speed = wind.get("/speed")
  let berth = port.get("/berth/{level}")
  report <- "{level} {speed} {berth}"
}

effect log(tide: secret, wind: secret, port: secret) {
  allow anyone
  let level = tide.get("/level")
  let noted = port.post("/notes", 3)
  let speed = wind.get("/speed")
  report <- "{level} {noted} {speed}"
  notes <- notes + 1
}

effect tack(tide: secret, wind: secret, port: secret) {
  allow anyone
  let level = tide.get("/level")
  let deep = level.length() > 3
  let speed = wind.get("/speed")
  if deep {
    let berth = port.get("/berth/deep")
    report <- "{berth} {speed}"
  } else {
    report <- "shallow {speed}"
  }
}

effect many(tide: secret, places: List[Text]) {
  allow anyone
  let levels = places.map(|place| tide.get("/level/{place}"))
  report <- levels.join(" ")
}

effect high(tide: secret, places: List[Text]) {
  allow anyone
  let found = places.find(|place| tide.get("/level/{place}") == "high")
  report <- found.default("none")
}

effect berths(tide: secret, port: secret, places: List[Text]) {
  allow anyone
  let found = places.filter(|place| tide.get("/level/{place}") == "high").map(|place| port.get("/berth/{place}"))
  report <- found.join(" ")
}

record Level { spot: Text, level: Text }

pure spots(place: Text) -> List[Text] { ["{place}/quay", "{place}/pier"] }

effect quays(tide: secret, places: List[Text]) {
  allow anyone
  let levels = places.flat_map(|place| ["{place}/quay", "{place}/pier"]).map(|spot| tide.get("/level/{spot}"))
  report <- levels.join(" ")
}

effect piers(tide: secret, places: List[Text]) {
  allow anyone
  let levels = places.flat_map(spots).map(|spot| Level { spot: spot, level: tide.get("/level/{spot}") })
  report <- levels.map(|level| "{level.spot}={level.level}").join(" ")
}
"#;

fn text(said: &str) -> Answer {
    Answer::Text(said.into())
}

// What a call asks of two systems, neither reading what the other answers, goes to both at once, and the call is
// run when both have answered, in whichever order they do.
#[test]
fn asks_that_do_not_read_each_other_go_together() {
    for first in [0, 1] {
        let mut world = World::new(compiled(HARBOUR), Ids::Seeded(1));
        world.logs.echo = false;
        world.session("anna", None);
        let (began, _) = world.window_call("sail", "anna", Vec::new(), Some("c1"));
        assert!(matches!(began, Outcome::Waiting), "{began:?}");
        let asks = world.take_asks();
        assert_eq!(asks.len(), 2, "the sea and the wind are asked together");
        let said = ["calm", "north"];
        world.answered(asks[first].0, Ok(text(said[first])));
        assert!(world.take_asks().is_empty(), "nothing is asked twice");
        assert_eq!(world.read("report"), Some(&Value::text("")), "it waits for the other answer");
        world.answered(asks[1 - first].0, Ok(text(said[1 - first])));
        assert_eq!(world.read("report"), Some(&Value::text("calm north")));
        let woken = world.take_woken();
        assert!(woken.iter().any(|w| w.id == "c1" && w.outcome.ok()), "{woken:?}");
    }
}

fn harbour() -> World {
    let mut world = World::new(compiled(HARBOUR), Ids::Seeded(1));
    world.logs.echo = false;
    world.session("anna", None);
    world
}

// What a service is asked: how, and the path.
fn asked(ask: &skelpy_runtime::outside::Ask) -> String {
    match ask {
        skelpy_runtime::outside::Ask::Answer { asked, .. } => asked.known_by(),
        _ => "not an ask of a service".into(),
    }
}

// An ask that reads what another answered waits for that answer, and goes with what was still to come.
#[test]
fn an_ask_that_reads_an_answer_waits_for_it() {
    let mut world = harbour();
    let (began, _) = world.window_call("dock", "anna", Vec::new(), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(asks.len(), 2, "the berth is asked by the level, which is not known yet");
    // The wind answers first: the berth still waits for the level.
    world.answered(asks[1].0, Ok(text("north")));
    assert!(world.take_asks().is_empty());
    world.answered(asks[0].0, Ok(text("high")));
    let then = world.take_asks();
    assert_eq!(then.len(), 1);
    assert!(asked(&then[0].1).contains("/berth/high"), "{}", asked(&then[0].1));
    world.answered(then[0].0, Ok(text("seven")));
    assert_eq!(world.read("report"), Some(&Value::text("high north seven")));
}

// The level answers first: the berth is asked at once, while the wind is still to answer.
#[test]
fn a_call_is_run_again_at_each_answer() {
    let mut world = harbour();
    let (began, _) = world.window_call("dock", "anna", Vec::new(), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    world.answered(asks[0].0, Ok(text("high")));
    let then = world.take_asks();
    assert_eq!(then.len(), 1, "the berth goes as soon as the level is known");
    assert!(asked(&then[0].1).contains("/berth/high"), "{}", asked(&then[0].1));
    world.answered(then[0].0, Ok(text("seven")));
    assert_eq!(world.read("report"), Some(&Value::text("")), "the wind has not answered");
    world.answered(asks[1].0, Ok(text("north")));
    assert_eq!(world.read("report"), Some(&Value::text("high north seven")));
}

// A post changes the system it goes to: it goes when every ask before it has answered, and nothing is asked after it
// until it has.
#[test]
fn a_post_goes_alone() {
    let mut world = harbour();
    let (began, _) = world.window_call("log", "anna", Vec::new(), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(asks.len(), 1, "only the level: the note waits for it, and the wind for the note");
    assert!(asked(&asks[0].1).contains("/level"));
    world.answered(asks[0].0, Ok(text("high")));
    let note = world.take_asks();
    assert_eq!(note.len(), 1, "the note goes alone");
    assert!(asked(&note[0].1).contains("/notes"), "{}", asked(&note[0].1));
    world.answered(note[0].0, Ok(text("kept")));
    let wind = world.take_asks();
    assert_eq!(wind.len(), 1);
    assert!(asked(&wind[0].1).contains("/speed"));
    world.answered(wind[0].0, Ok(text("north")));
    assert_eq!(world.read("report"), Some(&Value::text("high kept north")));
    assert_eq!(world.read("notes"), Some(&Value::Int(1)));
}

// A call fails as a run in the order of its lines would: by the first of its asks that fails, whichever answered
// first. So when the first fails the call fails at once, and what the other answers after is nothing's; and when the
// second fails, the call waits for the first, which may fail it another way.
#[test]
fn a_call_fails_by_the_first_ask_that_fails_in_the_order_of_its_lines() {
    let away = || Err(skelpy_runtime::outside::Fault::for_good("away"));
    let mut world = harbour();
    let (began, _) = world.window_call("sail", "anna", Vec::new(), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    world.answered(asks[0].0, away());
    let woken = world.take_woken();
    assert!(woken.iter().any(|w| w.id == "c1" && !w.outcome.ok()), "it fails with the sea: {woken:?}");
    world.answered(asks[1].0, Ok(text("north")));
    assert!(world.take_woken().is_empty(), "an answer nothing waits for wakes nothing");
    assert!(world.take_asks().is_empty());
    assert_eq!(world.read("report"), Some(&Value::text("")));

    let mut world = harbour();
    let (began, _) = world.window_call("sail", "anna", Vec::new(), Some("c2"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    world.answered(asks[1].0, away());
    assert!(world.take_woken().is_empty(), "the sea may still fail it first");
    world.answered(asks[0].0, Ok(text("high")));
    let woken = world.take_woken();
    assert!(woken.iter().any(|w| w.id == "c2" && !w.outcome.ok()), "it fails with the wind: {woken:?}");
    assert_eq!(world.read("report"), Some(&Value::text("")));
}

// A name made from an answer still to come does not hold what is asked after it, which reads neither; a line that
// chooses by it does, with everything after it.
#[test]
fn a_name_made_from_an_answer_does_not_hold_the_asks_after_it() {
    let mut world = harbour();
    let (began, _) = world.window_call("tack", "anna", Vec::new(), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    let paths: Vec<String> = asks.iter().map(|(_, ask)| asked(ask)).collect();
    assert_eq!(paths, ["get /level", "get /speed"], "the berth waits for what the `if` chooses");
    world.answered(asks[1].0, Ok(text("north")));
    assert!(world.take_asks().is_empty());
    world.answered(asks[0].0, Ok(text("high")));
    let then = world.take_asks();
    assert_eq!(then.iter().map(|(_, ask)| asked(ask)).collect::<Vec<_>>(), ["get /berth/deep"]);
    world.answered(then[0].0, Ok(text("nine")));
    assert_eq!(world.read("report"), Some(&Value::text("nine north")));
}

fn places(names: &[&str]) -> Vec<Value> {
    vec![Value::List(names.iter().map(|name| Value::text(*name)).collect::<Vec<Value>>().into())]
}

fn paths(asks: &[(u64, skelpy_runtime::outside::Ask)]) -> Vec<String> {
    asks.iter().map(|(_, ask)| asked(ask)).collect()
}

// What a `map` asks of each value goes together, and the call is run when each has its answer, in whichever order.
#[test]
fn the_asks_of_each_value_of_a_map_go_together() {
    let mut world = harbour();
    let (began, _) = world.window_call("many", "anna", places(&["east", "west", "north"]), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(paths(&asks), ["get /level/east", "get /level/west", "get /level/north"]);
    world.answered(asks[2].0, Ok(text("low")));
    world.answered(asks[0].0, Ok(text("high")));
    assert!(world.take_asks().is_empty(), "nothing is asked twice");
    assert_eq!(world.read("report"), Some(&Value::text("")));
    world.answered(asks[1].0, Ok(text("slack")));
    assert_eq!(world.read("report"), Some(&Value::text("high slack low")));
}

// As many asks of one call are on their way at once as may be, and the next goes as one of them is answered.
#[test]
fn a_call_has_so_many_asks_on_their_way_at_once() {
    let names: Vec<String> = (0..11).map(|n| format!("p{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut world = harbour();
    let (began, _) = world.window_call("many", "anna", places(&names), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(asks.len(), skelpy_core::bounds::ASKS_AT_ONCE);
    world.answered(asks[3].0, Ok(text("a")));
    let next = world.take_asks();
    assert_eq!(paths(&next), ["get /level/p8"], "one more goes as one is answered");
    let mut waiting: Vec<u64> = asks.iter().map(|(ticket, _)| *ticket).filter(|ticket| *ticket != asks[3].0).collect();
    waiting.push(next[0].0);
    let mut asked_in_all = asks.len() + 1;
    while let Some(ticket) = waiting.pop() {
        world.answered(ticket, Ok(text("a")));
        let more = world.take_asks();
        asked_in_all += more.len();
        waiting.extend(more.iter().map(|(ticket, _)| *ticket));
    }
    assert_eq!(asked_in_all, 11, "each is asked once");
    assert_eq!(world.read("report"), Some(&Value::text(["a"; 11].join(" ").as_str())));
}

// A chain that ends at the first value it finds asks one value at a time, as it asks none past that one.
#[test]
fn a_chain_that_ends_at_a_value_asks_one_at_a_time() {
    let mut world = harbour();
    let (began, _) = world.window_call("high", "anna", places(&["east", "west", "north"]), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(paths(&asks), ["get /level/east"]);
    world.answered(asks[0].0, Ok(text("low")));
    let asks = world.take_asks();
    assert_eq!(paths(&asks), ["get /level/west"]);
    world.answered(asks[0].0, Ok(text("high")));
    assert!(world.take_asks().is_empty(), "the north is not asked");
    assert_eq!(world.read("report"), Some(&Value::text("west")));
}

// What a later part of a chain asks of a value goes as soon as that value has what the part before asked.
#[test]
fn each_value_of_a_chain_goes_its_own_way() {
    let mut world = harbour();
    let (began, _) = world.window_call("berths", "anna", places(&["east", "west", "north"]), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(paths(&asks), ["get /level/east", "get /level/west", "get /level/north"]);
    world.answered(asks[1].0, Ok(text("high")));
    let west = world.take_asks();
    assert_eq!(paths(&west), ["get /berth/west"], "the west is asked its berth while the others wait");
    world.answered(asks[0].0, Ok(text("low")));
    assert!(world.take_asks().is_empty());
    world.answered(asks[2].0, Ok(text("high")));
    let north = world.take_asks();
    assert_eq!(paths(&north), ["get /berth/north"]);
    world.answered(north[0].0, Ok(text("nine")));
    world.answered(west[0].0, Ok(text("four")));
    assert_eq!(world.read("report"), Some(&Value::text("four nine")));
}

// Each value that a `flat_map` makes of a value asks by itself too, whether its function is written there or has a
// name, and so does a value that a record is made of.
#[test]
fn the_values_a_flat_map_makes_of_each_value_ask_together() {
    for (effect, shown) in [("quays", "a b c d"), ("piers", "east/quay=a east/pier=b west/quay=c west/pier=d")] {
        let mut world = harbour();
        let (began, _) = world.window_call(effect, "anna", places(&["east", "west"]), Some("c1"));
        assert!(matches!(began, Outcome::Waiting), "{effect}: {began:?}");
        let asks = world.take_asks();
        let all = ["get /level/east/quay", "get /level/east/pier", "get /level/west/quay", "get /level/west/pier"];
        assert_eq!(paths(&asks), all, "{effect}");
        for (at, said) in [(3, "d"), (0, "a"), (2, "c"), (1, "b")] {
            assert!(world.take_asks().is_empty(), "{effect}: nothing is asked twice");
            world.answered(asks[at].0, Ok(text(said)));
        }
        assert_eq!(world.read("report"), Some(&Value::text(shown)), "{effect}");
    }
}

// A call asks at most so many times in all: one that asks once more fails as busy, once what it asked before has
// answered, as it does when it asks one after another.
#[test]
fn a_call_that_asks_more_than_it_may_fails_as_busy_after_the_others_answered() {
    let most = skelpy_core::bounds::CALL_ASKS_MOST;
    let names: Vec<String> = (0..=most).map(|n| format!("p{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut world = harbour();
    let (began, _) = world.window_call("many", "anna", places(&names), Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let mut waiting: Vec<u64> = world.take_asks().iter().map(|(ticket, _)| *ticket).collect();
    let mut asked_in_all = waiting.len();
    while let Some(ticket) = waiting.pop() {
        assert!(world.take_woken().is_empty(), "it does not end while it waits");
        world.answered(ticket, Ok(text("a")));
        let more = world.take_asks();
        asked_in_all += more.len();
        waiting.extend(more.iter().map(|(ticket, _)| *ticket));
    }
    assert_eq!(asked_in_all, most);
    let woken = world.take_woken();
    assert!(
        woken.iter().any(|w| w.id == "c1" && matches!(&w.outcome, Outcome::Failed(why) if why == "busy")),
        "{woken:?}"
    );
    assert_eq!(world.read("report"), Some(&Value::text("")));
}

// All the calls together have so many asks on their way while one of them may have more than one: past it each call
// that begins to wait asks one at a time.
#[test]
fn past_as_many_asks_as_all_calls_have_at_once_a_call_asks_one_at_a_time() {
    let (each, most) = (skelpy_core::bounds::ASKS_AT_ONCE, skelpy_core::bounds::ASKS_AT_ONCE_MOST);
    let names: Vec<String> = (0..each + 2).map(|n| format!("p{n}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let mut world = harbour();
    for caller in 0..most / each {
        let window = format!("w{caller}");
        world.session(&window, None);
        let (began, _) = world.window_call("many", &window, places(&names), Some("c"));
        assert!(matches!(began, Outcome::Waiting), "{began:?}");
        assert_eq!(world.take_asks().len(), each);
    }
    world.session("late", None);
    let (began, _) = world.window_call("many", "late", places(&names), Some("c"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(paths(&asks), ["get /level/p0"]);
    world.answered(asks[0].0, Ok(text("a")));
    assert_eq!(paths(&world.take_asks()), ["get /level/p1"], "and the next as that one is answered");
}

// A program that sends a sailor's route to a model, after it read the sea of a service.
const ROUTES: &str = r#"purpose routing "Telling a sailor the way of their route"
secret tide = http("http://127.0.0.1:9", env("PATH")) keeps nothing
secret guide = model("http://127.0.0.1:9/v1/messages", "guide-1", env("PATH")) keeps nothing
shared advised = 0

effect advise(tide: secret, guide: secret, personal route of caller: Text) for routing {
  allow anyone
  let level = tide.get("/level")
  let said = guide.ask("The way of {route}") for routing
  advised <- advised + 1
}

effect advise_each(guide: secret, personal routes of caller: List[Text]) for routing {
  allow anyone
  let said = routes.map(|route| guide.ask("The way of {route}") for routing)
  advised <- advised + 3
}
"#;

// What sends a person's data goes only once every line before it has its answers, so none leaves for a call that a
// line before stops; what one line sends of each value of a list goes together.
#[test]
fn a_person_s_data_is_sent_once_the_lines_before_have_their_answers() {
    let mut world = World::new(compiled(ROUTES), Ids::Seeded(1));
    world.logs.echo = false;
    world.session("anna", None);
    let (began, _) = world.window_call("advise", "anna", vec![Value::text("north")], Some("c1"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(paths(&asks), ["get /level"], "the route waits for the sea");
    world.answered(asks[0].0, Err(skelpy_runtime::outside::Fault::for_good("away")));
    assert!(world.take_asks().is_empty(), "and is not sent for a call the sea stopped");
    assert!(world.take_woken().iter().any(|w| w.id == "c1" && !w.outcome.ok()));

    let (began, _) = world.window_call("advise", "anna", vec![Value::text("north")], Some("c2"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    world.answered(asks[0].0, Ok(text("high")));
    let asks = world.take_asks();
    assert_eq!(paths(&asks), ["ask The way of north"]);
    world.answered(asks[0].0, Ok(text("by the east")));
    assert_eq!(world.read("advised"), Some(&Value::Int(1)));

    let routes = places(&["north", "south", "west"]);
    let (began, _) = world.window_call("advise_each", "anna", routes, Some("c3"));
    assert!(matches!(began, Outcome::Waiting), "{began:?}");
    let asks = world.take_asks();
    assert_eq!(asks.len(), 3, "the routes of one line go together");
    for (ticket, _) in &asks {
        world.answered(*ticket, Ok(text("by the east")));
    }
    assert_eq!(world.read("advised"), Some(&Value::Int(4)));
}
