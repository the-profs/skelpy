//! What a server says in its log (docs/reference.md, "Commands"): each line once a minute, with how many more there were
//! of it; what a gate did not take, without what the message held; and what the program reads from the environment that
//! is not there.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_core::value::json::Json;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::cell::Cell;
use std::sync::Arc;

const START: i64 = 1_766_488_320_000;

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
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0;
    Arc::new(prog.unwrap_or_else(|why| panic!("it compiles: {why:?}")))
}

// A server without a log, whose clock runs, and whose lines say their times.
fn served(text: &str) -> World {
    let mut world = World::new(compiled(text), Ids::Seeded(4));
    world.logs.echo = false;
    world.logs.clock = Some(wall);
    world.start_clock(wall);
    world
}

const BANK: &str = "secret stripe_key = env(\"SKELPY_A_TEST_DOES_NOT_SET_THIS\")
shared n = 0
effect add(by: Int) {
  allow caller == operator or caller == stripe
  n <- n + by
}
gate stripe secret stripe_key key event: Text { add(by: Int) }
";

#[test]
fn a_line_said_again_in_a_minute_is_counted_and_said_once_after_it() {
    let mut world = served(BANK);
    for who in ["anna", "bruno", "anna", "anna"] {
        assert_eq!(world.call("add", who, vec![Value::Int(1)], None), Outcome::Failed("forbidden".into()));
        pass(1000);
    }
    assert_eq!(world.logs.lines.len(), 1, "{:?}", world.logs.lines);
    assert!(world.logs.lines[0].starts_with("2025-12-23T11:12:00.000Z refused add: its allow does not hold for "));
    // Another line does not wait for the first, and what was counted is said once its minute is over.
    world.server_log("the disk is slow");
    world.server_log("the disk is slow");
    pass(56_000);
    world.server_log("the disk is slow");
    let said: Vec<&str> = world.logs.lines[1..].iter().map(|line| &line[25..]).collect();
    assert_eq!(said, ["the disk is slow", "refused add, 3 more times in the minute after, by 2 callers"]);
    pass(60_000);
    world.server_log("the disk is quick");
    let said: Vec<&str> = world.logs.lines[3..].iter().map(|line| &line[25..]).collect();
    assert_eq!(said, ["the disk is slow, 2 more times in the minute after", "the disk is quick"]);
}

#[test]
fn a_message_a_gate_did_not_take_is_said_without_what_it_held() {
    let mut world = served(BANK);
    let said = |world: &World| world.logs.lines.last().map(|line| line[25..].to_string()).unwrap_or_default();
    world.deliver("stripe", "{}", "");
    assert_eq!(said(&world), "gate stripe is closed: its secret stripe_key is not set");
    assert!(world.hold_secret("stripe_key", "whsec"));
    world.deliver("stripe", "{}", &"0".repeat(64));
    assert_eq!(said(&world), "gate stripe refused a message that stripe_key does not sign");
    let signed = |world: &mut World, body: &str| {
        let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, b"whsec");
        let signature = skelpy_core::value::hex(ring::hmac::sign(&key, body.as_bytes()).as_ref());
        world.deliver("stripe", body, &signature)
    };
    let refused = signed(&mut world, r#"{"key": "evt_1", "call": "add", "args": ["Anna Rossi"]}"#);
    assert!(refused.why.is_some_and(|why| why.contains("Anna Rossi")), "its sender is told what was wrong");
    assert_eq!(said(&world), "gate stripe refused a message: its args are not what add takes");
    // A gate the program does not have is what anyone may ask for.
    let lines = world.logs.lines.len();
    world.deliver("nope", "{}", "");
    assert_eq!(world.logs.lines.len(), lines);
}

#[test]
fn what_the_environment_does_not_set_is_said_as_a_server_starts_and_when_a_program_that_follows_reads_more() {
    let line = |name: &str, needs: &str| {
        format!("{name} is not set, so what needs {needs} is refused until the server starts with it")
    };
    let texts = |world: &World| world.logs.lines.iter().map(|line| line[25..].to_string()).collect::<Vec<_>>();
    let mut world = served(BANK);
    world.say_unset();
    let first = line("SKELPY_A_TEST_DOES_NOT_SET_THIS", "stripe_key");
    assert_eq!(texts(&world), std::slice::from_ref(&first));
    let Ok(Json::Object(status)) = world.operator_read("status", &[]) else { panic!("a status") };
    let unset = status.iter().find(|(name, _)| name == "unset").map(|(_, value)| value.clone());
    assert_eq!(unset, Some(Json::List(vec![Json::Text("SKELPY_A_TEST_DOES_NOT_SET_THIS".into())])));
    // The same program run again, as under `skelpy dev`, says nothing, and one that reads another says what is not set.
    let mut again = served(BANK);
    again.carry_over(&mut world);
    assert_eq!(texts(&again), std::slice::from_ref(&first));
    pass(60_000);
    let more = format!("{BANK}secret mail_key = env(\"SKELPY_NOR_THIS\")\n");
    let mut next = served(&more);
    next.carry_over(&mut again);
    assert_eq!(texts(&next), [first.clone(), first, line("SKELPY_NOR_THIS", "mail_key")]);
}
