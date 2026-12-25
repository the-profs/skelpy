//! A log held to the steps of `migrate` that made its rows when it opens, the kinds of its header read as the program
//! reads them, and the stand-in of a database in tests reading what the compiler takes as a query.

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

fn written(name: &str, program: &str, effect: &str, arg: Value) -> PathBuf {
    let base = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("steps-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let mut world = World::open(&compiled(program), &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call(effect, "anna", vec![arg], None).ok());
    path
}

fn opened(text: &str, path: &Path) -> Result<World, Vec<String>> {
    World::open(&compiled(text), path, Ids::Seeded(3))
}

// Version 2 of a program: its rows of Order are at version 2, with `cents`.
const SECOND: &str = "record Order {\n  id: Id\n  cents: Int\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Int) {\n  Order { id: id, cents: price }\n}\n\nshared orders: List[Order] = []\n\neffect place(cents: Int) {\n  allow anyone\n  orders[caller] <- Order { id: caller, cents: cents }\n}\n";

// Version 3 changes the literal of the earlier step, so that step 2 -> 3 reads `amount`, a field the rows at version 2
// in the log never had: the log is refused when it opens, and no row is made with `total: none`.
#[test]
fn a_log_at_a_later_version_is_held_to_the_steps_that_made_its_rows() {
    let path = written("later", SECOND, "place", Value::Int(5));
    let third = "record Order {\n  id: Id\n  total: Int\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Int) {\n  Order { id: id, amount: price }\n}\n\nmigrate Order 2 -> 3 {\n  Order { id: id, total: amount }\n}\n\nshared orders: List[Order] = []\n";
    match opened(third, &path) {
        Err(why) => {
            assert!(why.join("\n").contains("migrate Order 1 -> 2 is not the one that made the rows"), "{why:?}");
        }
        Ok(world) => {
            let orders = world.read("orders").expect("orders");
            let order = orders.items().first().cloned().expect("one order");
            panic!("the log opened, and its order is {} (total should be an Int)", order.show());
        }
    }
}

// `Money[EUR]` is the kind the header writes `Money[eur]`: a step that writes the currency in capitals reads the rows.
#[test]
fn a_step_that_writes_the_currency_in_capitals_reads_the_same_kind() {
    let first = "record Order {\n  id: Id\n  price: Money[eur]\n}\n\nshared orders: List[Order] = []\n\neffect place(price: Money[eur]) {\n  allow anyone\n  orders[caller] <- Order { id: caller, price: price }\n}\n";
    let path = written(
        "currency",
        first,
        "place",
        Value::Money { amount: 500, currency: skelpy_core::value::Currency::of("EUR").expect("a currency") },
    );
    let next = "record Order {\n  id: Id\n  total: Money[eur]\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Money[EUR]) {\n  Order { id: id, total: price }\n}\n\nshared orders: List[Order] = []\n";
    let opened = opened(next, &path);
    assert!(opened.is_ok(), "refused: {:?}", opened.err());
}

// A query that starts with `with` reads, as the compiler takes it; the stand-in does not read one, and says so rather
// than calling it a write.
#[test]
fn the_stand_in_does_not_call_a_with_query_a_write() {
    let mut db = skelpy_runtime::outside::memory::Database::new();
    let why = skelpy_runtime::outside::memory::run_query(
        &mut db,
        "with t as (select id from items) select id from t",
        &[],
        false,
    )
    .err()
    .unwrap_or_default();
    assert!(!why.contains("a write is sent by exec") && why.contains("not a with"), "{why}");
}
