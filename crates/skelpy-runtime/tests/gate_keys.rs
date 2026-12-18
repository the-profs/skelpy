//! The keys of a gate: a key a gate took is let go of after the time its gate keeps it, and that time survives a
//! checkpoint and a restart; a key taken in a commit a checkpoint follows is kept.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, World};
use std::sync::Arc;

const APP: &str = "secret stripe_key = env(\"STRIPE_KEY\")

gate stripe secret stripe_key key event: Text {
  paid(n: Int)
}

shared settled = 0
shared other = 0

effect paid(n: Int) {
  allow caller == stripe
  settled <- settled + n
}

effect bump() {
  allow anyone
  other <- other + 1
}
";

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

const DAY: i64 = 86_400_000;

fn bumps(world: &mut World, n: usize) {
    for _ in 0..n {
        assert!(world.call("bump", "anna", Vec::new(), None).ok());
    }
}

// A key taken on day 0, a checkpoint on day 20 that keeps it with its hour, a restart, and the same message on day 35:
// the gate keeps its keys thirty days, so the message is new and runs.
#[test]
fn a_gate_key_taken_before_a_checkpoint_is_let_go_of_thirty_days_after_it_was_taken_also_after_a_restart() {
    let base = std::env::temp_dir().join(format!("skelpy-gate-keys-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(APP);
    let token = "stripe\0evt_1";
    {
        let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("made");
        world.logs.echo = false;
        world.checkpoint_every(1);
        world.session("anna", None);
        let first = world.take_gate("stripe", "paid", vec![Value::Int(1)], token, None);
        assert!(first.outcome.ok() && !first.duplicate);
        world.advance(20 * DAY).expect("the clock moves");
        bumps(&mut world, 60);
        let checkpoints = std::fs::read_dir(path.join("checkpoints")).map_or(0, Iterator::count);
        assert!(checkpoints > 0, "a checkpoint was written on day 20");
    }
    let mut again = World::open(&prog, &path, Ids::Seeded(5)).expect("opens from its checkpoint");
    again.logs.echo = false;
    again.session("anna", None);
    // Within thirty days of day 0 the message is not run again.
    again.advance(5 * DAY).expect("the clock moves");
    let within = again.take_gate("stripe", "paid", vec![Value::Int(1)], token, None);
    assert!(within.duplicate, "day 25: the key is still kept");
    // Day 35: the key was taken 35 days ago, and is let go of.
    again.advance(10 * DAY).expect("the clock moves");
    let after = again.take_gate("stripe", "paid", vec![Value::Int(1)], token, None);
    let _ = std::fs::remove_dir_all(&base);
    assert!(
        !after.duplicate,
        "day 35: a key taken on day 0 is kept past thirty days, as the restart stamped it with the checkpoint's day 20"
    );
}

// The same, for a server that restarts and checkpoints every twenty days: a key is let go of all the same, so what a
// server holds of the keys is what came in the time its gates keep them.
#[test]
fn a_server_that_restarts_more_often_than_a_gate_keeps_its_keys_lets_them_go_all_the_same() {
    let base = std::env::temp_dir().join(format!("skelpy-gate-keys-restarts-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(APP);
    let token = "stripe\0evt_1";
    {
        // No checkpoint with the commit of the message (see the last test of this file).
        let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("made");
        world.logs.echo = false;
        world.session("anna", None);
        assert!(!world.take_gate("stripe", "paid", vec![Value::Int(1)], token, None).duplicate);
    }
    // Five restarts, each twenty days after the last, each after a checkpoint: a hundred days in all.
    for _ in 0..5 {
        let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("opens");
        world.logs.echo = false;
        world.checkpoint_every(1);
        world.session("anna", None);
        world.advance(20 * DAY).expect("the clock moves");
        bumps(&mut world, 60);
    }
    let mut last = World::open(&prog, &path, Ids::Seeded(5)).expect("opens");
    last.logs.echo = false;
    last.session("anna", None);
    let after = last.take_gate("stripe", "paid", vec![Value::Int(1)], token, None);
    let _ = std::fs::remove_dir_all(&base);
    assert!(!after.duplicate, "a key taken a hundred days ago is still held, as each restart stamped it again");
}

// A message whose commit is followed at once by a checkpoint: the checkpoint holds the key, so after a restart the same
// message sent again is a duplicate, also for a world used without holding its commits, as an embedding or a tool is.
#[test]
fn a_gate_key_taken_in_the_commit_a_checkpoint_follows_is_kept_after_a_restart() {
    let base = std::env::temp_dir().join(format!("skelpy-gate-keys-lost-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(APP);
    let token = "stripe\0evt_1";
    {
        let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("made");
        world.logs.echo = false;
        world.checkpoint_every(1);
        world.session("anna", None);
        assert!(!world.take_gate("stripe", "paid", vec![Value::Int(1)], token, None).duplicate);
        assert!(world.take_gate("stripe", "paid", vec![Value::Int(1)], token, None).duplicate);
        assert_eq!(world.read("settled"), Some(&Value::Int(1)));
    }
    let mut again = World::open(&prog, &path, Ids::Seeded(5)).expect("opens");
    again.logs.echo = false;
    let sent_again = again.take_gate("stripe", "paid", vec![Value::Int(1)], token, None);
    let settled = again.read("settled").cloned();
    let _ = std::fs::remove_dir_all(&base);
    assert!(sent_again.duplicate, "the message sent again after a restart runs again");
    assert_eq!(settled, Some(Value::Int(1)), "paid twice");
}
