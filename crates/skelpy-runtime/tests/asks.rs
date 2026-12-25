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
    let source = "purpose support \"Helping\"\n\nrecord Customer {\n  id: Id\n  personal email of id: Text for support\n}\n\nsecret crm = sqlite(\"crm.db\")\nshared n = 0\n\neffect count_them(crm: secret) {\n  allow anyone\n  let rows = crm.query[Customer](\"select id, email from customers\")\n  n <- count(rows) { r in true }\n}\n";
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
