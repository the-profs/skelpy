//! A log written by one version of a program, opened by the next: each row brought through the steps of `migrate`, the
//! first held to the fields it says it reads, and a log that a step cannot read refused, with why.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

const FIRST: &str = "record Order {\n  id: Id\n  price: Int\n}\n\nshared orders: List[Order] = []\n\neffect place(price: Int) {\n  allow anyone\n  orders[caller] <- Order { id: caller, price: price }\n}\n";

// A log of the first version, with anna's order of 5, in a folder of its own.
fn written(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-migrate-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let mut world = World::open(&compiled(FIRST), &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call("place", "anna", vec![Value::Int(5)], None).ok());
    path
}

fn opened(text: &str, path: &Path) -> Result<World, Vec<String>> {
    World::open(&compiled(text), path, Ids::Seeded(3))
}

fn one_order(world: &World) -> Value {
    let orders = world.read("orders").expect("orders");
    orders.items().first().cloned().expect("one order")
}

#[test]
fn a_row_goes_through_each_step_with_the_fields_the_first_says_it_reads() {
    let path = written("steps");
    let next = "enum State { Open Paid }\n\nrecord Order {\n  id: Id\n  total: Money[eur]\n  state: State\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Int) {\n  Order { id: id, cents: price * 100 }\n}\n\nmigrate Order 2 -> 3 {\n  Order { id: id, total: cents eur, state: Open }\n}\n\nshared orders: List[Order] = []\n";
    let world = opened(next, &path).expect("the log opens");
    let order = one_order(&world);
    assert_eq!(order.field("total").map(Value::show).as_deref(), Some("EUR 5.00"), "a price of 5 is 500 cents");
    assert_eq!(order.field("state"), Some(&Value::Tag("Open".into())), "a tag in a step is the tag");
    assert!(order.field("price").is_none() && order.field("cents").is_none(), "{}", order.show());
}

#[test]
fn a_step_that_reads_a_field_as_another_kind_than_the_log_holds_is_refused_when_the_log_opens() {
    let path = written("kind");
    let next = "record Order {\n  id: Id\n  label: Text\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Text) {\n  Order { id: id, label: price }\n}\n\nshared orders: List[Order] = []\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(
        why.contains("migrate Order 1 -> 2 reads price: Text, and the log holds Order at version 1, where its rows hold price: Int"),
        "{why}"
    );
    let next = "record Order {\n  id: Id\n  label: Text\n}\n\nmigrate Order 1 -> 2 (id: Id, title: Text) {\n  Order { id: id, label: title }\n}\n\nshared orders: List[Order] = []\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(why.contains("where its rows have no title"), "{why}");
}

#[test]
fn a_record_changed_without_a_step_is_told_the_step_with_what_the_log_holds() {
    let path = written("missing");
    let next = "record Order {\n  id: Id\n  total: Money[eur]\n}\n\nshared orders: List[Order] = []\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(why.contains("write migrate Order 1 -> 2 (id: Id, price: Int) { Order { ... } }"), "{why}");
}

#[test]
fn a_step_that_stops_on_a_row_refuses_the_log() {
    let path = written("stops");
    let next = "record Order {\n  id: Id\n  share: Int\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Int) {\n  Order { id: id, share: price / 0 }\n}\n\nshared orders: List[Order] = []\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(why.contains("migrate Order 1 -> 2 stops on a row of Order: "), "{why}");
}

const NESTED: &str = r#"record Line {
  id: Id
  price: Int
}

record Order {
  id: Id
  lines: List[Line]
  best: Option[Line]
  named: Map[Text, (Int, Line)]
}

shared orders: List[Order] = []

effect place(price: Int) {
  allow anyone
  let line = Line { id: caller, price: price }
  orders[caller] <- Order { id: caller, lines: [line, line], best: some(line), named: ["a": (1, line)] }
}
"#;

// The lines go through two steps and the order through one, which reads its lines and makes one of its own.
const NESTED_NEXT: &str = r"record Line {
  id: Id
  total: Money[eur]
  count: Int
}

record Order {
  id: Id
  lines: List[Line]
  best: Option[Line]
  named: Map[Text, (Int, Line)]
}

migrate Line 1 -> 2 (id: Id, price: Int) {
  Line { id: id, cents: price * 100 }
}

migrate Line 2 -> 3 {
  Line { id: id, total: cents eur, count: 1 }
}

migrate Order 1 -> 2 (id: Id, lines: List[Line], best: Option[Line], named: Map[Text, (Int, Line)]) {
  Order { id: id, lines: append(lines, Line { id: id, total: sum(lines, 0 eur) { l in l.total }, count: 2 }), best: best, named: named }
}

shared orders: List[Order] = []

effect touch(id: Id) {
  allow anyone
  if orders[id] is some(order) { orders[id].best <- none }
}
";

#[test]
fn a_record_inside_a_row_goes_through_its_steps_before_the_row_goes_through_its_own() {
    let base = std::env::temp_dir().join(format!("skelpy-migrate-nested-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let mut world = World::open(&compiled(NESTED), &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call("place", "anna", vec![Value::Int(5)], None).ok());
    drop(world);
    let said = |world: &World| {
        let order = one_order(world);
        let ids = order.field("id").expect("an id").show();
        order.show().replace(&ids, "me")
    };
    let line = "{ count: 1, id: me, total: EUR 5.00 }";
    let lines = format!("[{line}, {line}, {{ count: 2, id: me, total: EUR 10.00 }}]");
    let whole = |best: &str| format!("{{ best: {best}, id: me, lines: {lines}, named: [a: (1, {line})] }}");
    let mut world = opened(NESTED_NEXT, &path).expect("the log opens");
    world.logs.echo = false;
    assert_eq!(said(&world), whole(&format!("some({line})")));
    world.checkpoint_every(1);
    let id = one_order(&world).field("id").cloned().expect("an id");
    assert!(world.call("touch", "anna", vec![id], None).ok());
    assert_eq!(said(&world), whole("none"));
    drop(world);
    // From the checkpoint, whose rows are at their versions now, and from the events, read from the start.
    assert_eq!(said(&opened(NESTED_NEXT, &path).expect("the log opens")), whole("none"));
    for checkpoint in std::fs::read_dir(path.join("checkpoints")).expect("the checkpoints") {
        std::fs::remove_file(checkpoint.expect("one").path()).expect("it is taken away");
    }
    assert_eq!(said(&opened(NESTED_NEXT, &path).expect("the log opens")), whole("none"));
}
