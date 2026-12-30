//! The log as it was before a changed program wrote in it, kept in a folder of its own, and put back for the version of
//! the program before.

use skelpy_core::check::program::Program;
use skelpy_core::package::read::resolve_program;
use skelpy_core::value::Value;
use skelpy_runtime::log::before::before_of;
use skelpy_runtime::log::restore::{Keep, restore};
use skelpy_runtime::world::{Ids, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FIRST: &str = "record Order {
  id: Id
  price: Int
}

shared orders: List[Order] = []

effect place(price: Int) {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, price: price }
}
";

const SECOND: &str = "record Order {
  id: Id
  cents: Int
}

migrate Order 1 -> 2 (id: Id, price: Int) { Order { id: id, cents: price * 100 } }

shared orders: List[Order] = []

effect place(price: Int) {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, cents: price * 100 }
}
";

fn compiled(text: &str) -> Arc<Program> {
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(resolve_program(text, &tree, "app.sky", false).0.expect("it compiles"))
}

fn folder(name: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("before-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base.join("app.sky.log")
}

fn opened(text: &str, path: &Path) -> Result<World, Vec<String>> {
    let mut world = World::open(&compiled(text), path, Ids::Seeded(3))?;
    world.logs.echo = false;
    Ok(world)
}

fn place(world: &mut World, price: i64) {
    assert!(world.call("place", "anna", vec![Value::Int(price)], None).ok());
}

// The numbers of the events of a log, read with the program that wrote it last.
fn events(text: &str, path: &Path) -> Vec<i64> {
    let world = World::reading(&compiled(text), path).expect("a log");
    world.history().expect("its events").iter().map(|event| event.seq).collect()
}

fn said(world: &World) -> usize {
    world.logs.lines.iter().filter(|line| line.contains("is kept in")).count()
}

#[test]
fn the_log_a_changed_program_writes_in_is_kept_as_it_was_and_goes_back_to_the_version_before() {
    let path = folder("back");
    let mut world = opened(FIRST, &path).expect("made");
    world.session("anna", None);
    place(&mut world, 5);
    place(&mut world, 6);
    drop(world);
    // The same program, and one that only opens the log, keep nothing.
    let mut world = opened(FIRST, &path).expect("the log opens");
    place(&mut world, 7);
    assert_eq!(said(&world), 0);
    drop(world);
    drop(opened(SECOND, &path).expect("the log opens"));
    assert!(!before_of(&path).exists());
    let mut world = opened(SECOND, &path).expect("the log opens");
    place(&mut world, 8);
    place(&mut world, 9);
    assert_eq!(said(&world), 1, "{:?}", world.logs.lines);
    drop(world);
    let why = opened(FIRST, &path).err().expect("the version before does not read what the next one wrote").join("\n");
    assert!(why.contains("Order"), "{why}");
    let replaced = restore(&path, &before_of(&path), Keep::Lacked)
        .expect("put back")
        .expect("what the next one wrote is kept too");
    let world = opened(FIRST, &path).expect("the version before goes on");
    assert_eq!(world.read("orders").expect("orders").items().len(), 3);
    drop(world);
    assert_eq!(events(SECOND, &replaced.path).len(), 5);
}

#[test]
fn a_log_of_many_segments_is_kept_whole_whatever_is_written_after() {
    let path = folder("segments");
    let mut world = opened(FIRST, &path).expect("made");
    world.segment_bytes(400);
    world.session("anna", None);
    for price in 0..60 {
        place(&mut world, price);
    }
    drop(world);
    let held = events(FIRST, &path);
    assert!(path.join("archive").is_dir() || std::fs::read_dir(path.join("segments")).expect("segments").count() > 4);
    let mut world = opened(SECOND, &path).expect("the log opens");
    world.segment_bytes(400);
    for price in 0..60 {
        place(&mut world, price);
    }
    drop(world);
    assert_eq!(events(FIRST, &before_of(&path)), held);
    assert_eq!(events(SECOND, &path).len(), 120);
}
