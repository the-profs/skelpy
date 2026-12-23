//! A log the build 0.6.0 wrote, whose times are whole numbers, opened by a world of the program after two migrations:
//! what waits in it, a job and a message, runs with its times, and a checkpoint and what follows it hold times.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn case() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/cases/flows/logs/times")
}

fn program() -> Arc<Program> {
    let source = std::fs::read_to_string(case().join("app.sky")).expect("the program");
    let tree = skelpy_runtime::disk::DiskTree::new(case());
    let read = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false);
    Arc::new(read.0.expect("it compiles"))
}

fn copied(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("the log") {
        let entry = entry.expect("a file");
        let at = to.join(entry.file_name());
        if entry.path().is_dir() {
            copied(&entry.path(), &at);
        } else {
            std::fs::copy(entry.path(), at).expect("a copy");
        }
    }
}

fn asked(world: &mut World, effect: &str) -> Value {
    match world.call(effect, "anna", Vec::new(), None) {
        Outcome::Done(value) => value,
        other => panic!("{effect}: {other:?}"),
    }
}

#[test]
fn what_waits_in_a_log_of_before_runs_with_its_times() {
    let prog = program();
    let base = std::env::temp_dir().join(format!("skelpy-times-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let path = base.join("app.sky.log");
    copied(&case().join("app.sky.log"), &path);
    let open = || {
        let mut world = World::open(&prog, &path, Ids::Seeded(5)).expect("the log opens");
        world.logs.echo = false;
        world.checkpoint_every(2);
        world
    };
    let mut world = open();
    assert_eq!(asked(&mut world, "show").show(), "60d, 0 expired, 0 told");
    assert_eq!(asked(&mut world, "kept"), Value::Bool(true));
    world.advance(120_000).expect("the clock moves");
    assert_eq!(asked(&mut world, "show").show(), "60d, 2 expired, 2 told");
    let made = asked(&mut world, "hold");
    assert!(matches!(made, Value::Time(_)), "{made:?}");
    drop(world);
    // From a checkpoint, and the events after it.
    let mut world = open();
    assert_eq!(asked(&mut world, "show").show(), "60d 1h, 2 expired, 2 told");
    assert_eq!(asked(&mut world, "kept"), Value::Bool(true));
    world.advance(120_000).expect("the clock moves");
    assert_eq!(asked(&mut world, "show").show(), "60d 1h, 3 expired, 3 told");
    drop(world);
    let _ = std::fs::remove_dir_all(&base);
}
