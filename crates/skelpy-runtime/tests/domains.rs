//! Domains of several rows (docs/design/domains.md): what reaches a domain's rows, what is left when a root goes, what
//! a window and a restart see, and what a call in a domain costs among many domains.

use skelpy_core::check::program::Program;
use skelpy_core::package::Failure;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::sync::Arc;
use std::time::Instant;

// A folder of its own for each program, also when tests run at once.
static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn program(name: &str, source: &str, page: Option<&str>) -> Arc<Program> {
    let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("skelpy-domains-{name}-{made}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).unwrap();
    std::fs::write(dir.join("app.sky"), source).unwrap();
    if let Some(page) = page {
        std::fs::write(dir.join("Page.skyview"), page).unwrap();
    }
    let read = skelpy_core::syntax::lexer::read_source(source);
    let tree = skelpy_runtime::disk::DiskTree::new(dir.clone());
    let prog = skelpy_core::package::read::resolve_program(&read, &tree, "app.sky", false).0.expect("it compiles");
    let _ = std::fs::remove_dir_all(&dir);
    Arc::new(prog)
}

const BASE: &str = "record Order {
  id: Id
  total: Int
}

record Line of Order {
  id: Id
  price: Int
}

shared orders: List[Order] = []
shared lines: List[Line] = []

effect open(price: Int) -> Id {
  allow anyone
  let o = Id.new()
  orders[o] <- Order { id: o, total: price }
  let l = Id.new()
  lines[l] <- Line { id: l, order: o, price: price }
  o
}

effect add_line(order: Id, price: Int) locks orders[order] {
  allow anyone
  let id = Id.new()
  lines[id] <- Line { id: id, price: price }
}

effect shut(order: Id) locks orders[order] {
  allow anyone
  drop orders[order]
}
";

fn world_of(extra: &str, page: Option<&str>) -> World {
    let source = format!("{BASE}\n{extra}");
    let mut world = World::new(program("w", &source, page), Ids::Seeded(7));
    world.logs.echo = false;
    world.session("anna", None);
    world
}

fn open(world: &mut World, price: i64) -> Value {
    match world.call("open", "anna", vec![Value::Int(price)], None) {
        Outcome::Done(id) => id,
        other => panic!("open: {other:?}"),
    }
}

fn lines_of(world: &World, order: &Value) -> usize {
    let Some(Value::List(rows)) = world.read("lines") else { panic!("lines") };
    rows.iter().filter(|row| row.field("order") == Some(order)).count()
}

fn all_lines(world: &World) -> usize {
    let Some(Value::List(rows)) = world.read("lines") else { panic!("lines") };
    rows.len()
}

// Why the base with more does not compile, or nothing when it does.
fn refused(name: &str, extra: &str) -> Option<String> {
    let source = format!("{BASE}\n{extra}");
    let read = skelpy_core::syntax::lexer::read_source(&source);
    let dir = std::env::temp_dir().join(format!("skelpy-domains-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("app.sky"), &source).unwrap();
    let tree = skelpy_runtime::disk::DiskTree::new(dir.clone());
    let compiled = skelpy_core::package::read::resolve_program(&read, &tree, "app.sky", false).0;
    let _ = std::fs::remove_dir_all(&dir);
    match compiled {
        Ok(_) => None,
        Err(Failure::Mistake(mistake)) => Some(mistake.reason),
        Err(other) => panic!("{other:?}"),
    }
}

// An effect of no domain that calls one in a domain: inside, `lines` are that order's, and what it wrote is put back
// among the other orders' lines when it ends.
#[test]
fn a_call_into_a_domain_from_none_keeps_the_other_orders_lines() {
    let mut world = world_of(
        "effect outer(order: Id) {
  allow anyone
  add_line(order, 5)
  add_line(order, 6)
}
",
        None,
    );
    let o = open(&mut world, 1);
    let p = open(&mut world, 2);
    assert!(world.call("outer", "anna", vec![o.clone()], None).ok());
    assert_eq!(lines_of(&world, &o), 3, "the order called in has its new lines");
    assert_eq!(lines_of(&world, &p), 1, "the other order keeps its line");
    assert_eq!(all_lines(&world), 4);
    // The same rows after a restart, in the same order: a commit that makes two rows is read back with them in the
    // order they were made.
    let again = world.restarted();
    assert_eq!(world.read("lines"), again.read("lines"));
}

// An effect that makes an order and then calls one in its domain: the line made outside is read inside as the order's.
#[test]
fn a_call_into_the_domain_of_an_order_just_made_reads_its_first_line() {
    let mut world = world_of(
        "effect open_two(price: Int) -> Id {
  allow anyone
  let o = Id.new()
  orders[o] <- Order { id: o, total: price }
  let l = Id.new()
  lines[l] <- Line { id: l, order: o, price: price }
  add_line(o, price)
  o
}
",
        None,
    );
    let p = open(&mut world, 2);
    let Outcome::Done(o) = world.call("open_two", "anna", vec![Value::Int(7)], None) else { panic!("open_two") };
    assert_eq!(lines_of(&world, &o), 2);
    assert_eq!(lines_of(&world, &p), 1);
}

// An effect of no domain that calls one in a domain holds that domain from its start, as the effect it calls does.
#[test]
fn a_call_into_a_domain_holds_it_from_its_start() {
    let source = format!(
        "{BASE}
effect outer(order: Id) {{
  allow anyone
  add_line(order, 5)
}}
"
    );
    let prog = program("needs", &source, None);
    let effect = prog.effect("outer").expect("outer");
    let needs = skelpy_core::check::domain::nested_domain_needs(&prog, effect);
    assert!(needs.iter().any(|need| need.key == "3:orders:order"), "{needs:?}");
    assert!(needs.iter().any(|need| need.key == "2:lines"), "{needs:?}");
}

// A root is dropped in its domain: outside it, nothing would hold its lines.
#[test]
fn a_root_is_dropped_in_its_domain_only() {
    assert_eq!(
        refused(
            "kill",
            "effect kill(order: Id) {
  allow anyone
  drop orders[order]
}
"
        )
        .as_deref(),
        Some(
            "orders is the roots of domains, and effect kill drops a row of it in that row's domain, which holds the rows that go with it"
        )
    );
}

// Outside its domain, a line is a first line of an order made with it, built in the effect: one a pure built may say
// another order.
#[test]
fn a_line_written_outside_its_domain_is_built_in_the_effect() {
    assert_eq!(
        refused(
            "pure",
            "pure mk(id: Id, o: Id, price: Int) -> Line { Line { id: id, order: o, price: price } }

effect open_into(other: Id, price: Int) -> Id {
  allow anyone
  let o = Id.new()
  orders[o] <- Order { id: o, total: price }
  let l = Id.new()
  lines[l] <- mk(l, other, price)
  o
}
"
        )
        .as_deref(),
        Some(
            "lines written outside its domain is a row of the domain of a row of orders made with it, by a new Id, as Line { ..., order: o } with o the Id made for the root"
        )
    );
    assert_eq!(
        refused(
            "built",
            "effect open_built(price: Int) -> Id {
  allow anyone
  let o = Id.new()
  orders[o] <- Order { id: o, total: price }
  let l = Id.new()
  let line = Line { id: l, order: o, price: price }
  lines[l] <- line
  o
}
"
        )
        .as_deref(),
        None
    );
}

// The field of a domain is the server's: written once, when a line is made.
#[test]
fn the_field_of_a_domain_is_not_written_by_hand() {
    assert_eq!(
        refused(
            "move",
            "effect move(order: Id, id: Id, to: Id) locks orders[order] {
  allow anyone
  lines[id].order <- to
}
"
        )
        .as_deref(),
        Some("order of a row of lines is the Order it belongs to, and the compiler adds it")
    );
}

// An order with more lines than one commit holds is dropped: its lines go in events of a bounded size after it.
#[test]
fn an_order_with_many_lines_can_be_dropped() {
    let mut world = world_of("", None);
    let o = open(&mut world, 1);
    let p = open(&mut world, 2);
    for n in 0..3_000 {
        assert!(world.call("add_line", "anna", vec![o.clone(), Value::Int(n)], None).ok());
    }
    let outcome = world.call("shut", "anna", vec![o.clone()], None);
    assert!(outcome.ok(), "shut: {outcome:?}");
    assert_eq!(all_lines(&world), 1);
    assert_eq!(lines_of(&world, &p), 1);
    let again = world.restarted();
    assert_eq!(all_lines(&again), 1);
}

// An order dropped by an effect of no domain that calls one in its domain takes its lines too.
#[test]
fn an_order_dropped_through_a_call_into_its_domain_takes_its_lines() {
    let mut world = world_of(
        "effect close_it(order: Id) {
  allow anyone
  shut(order)
}
",
        None,
    );
    let o = open(&mut world, 1);
    let p = open(&mut world, 2);
    assert!(world.call("close_it", "anna", vec![o.clone()], None).ok());
    assert_eq!(lines_of(&world, &o), 0);
    assert_eq!(lines_of(&world, &p), 1);
}

const PAGE: &str = "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <main>
  <p s-for=\"c in app.every_line key c.id\">{c.price}</p>
  </main>
</template>
";

const FLOWS: &str = "view LineCard(Line) {
  allow anyone
  id
  price
}
export flow every_line(lines) as LineCard limit 50
";

// A window's flow over the lines, after calls in two domains: every order's lines, as the state holds them.
#[test]
fn a_flow_over_the_lines_shows_every_domain() {
    let mut world = world_of(FLOWS, Some(PAGE));
    let o = open(&mut world, 1);
    let p = open(&mut world, 2);
    assert!(world.call("add_line", "anna", vec![o.clone(), Value::Int(3)], None).ok());
    assert!(world.call("add_line", "anna", vec![p.clone(), Value::Int(4)], None).ok());
    let sent = world.fanout(|world| world.snapshot("anna", true).unwrap());
    let Some(Value::List(rows)) = sent.field("env").and_then(|env| env.field("every_line")) else {
        panic!("every_line in {}", sent.show())
    };
    assert_eq!(rows.len(), 4, "the window shows the 4 lines of both orders");
    assert!(world.call("shut", "anna", vec![o.clone()], None).ok());
    let sent = world.fanout(|world| world.snapshot("anna", true).unwrap());
    let Some(Value::List(rows)) = sent.field("env").and_then(|env| env.field("every_line")) else {
        panic!("every_line in {}", sent.show())
    };
    assert_eq!(rows.len(), 2, "the window shows the 2 lines of the order left");
}

// A call in the domain of an order that is not there, never made or dropped before, writes none of its lines.
#[test]
fn no_line_is_made_in_the_domain_of_an_order_that_is_not_there() {
    let mut world = world_of("", None);
    let o = open(&mut world, 1);
    assert!(world.call("shut", "anna", vec![o.clone()], None).ok());
    let ghost = world.new_id();
    let first = world.call("add_line", "anna", vec![ghost, Value::Int(5)], None);
    let again = world.call("add_line", "anna", vec![o.clone(), Value::Int(5)], None);
    assert_eq!(first, Outcome::Failed("unavailable".into()));
    assert_eq!(again, Outcome::Failed("unavailable".into()));
    assert_eq!(all_lines(&world), 0);
}

// The state after calls in domains, a root dropped with its lines, read again from the log: the same.
#[test]
fn a_restart_reads_the_same_domains() {
    let mut world = world_of("", None);
    let mut ids = Vec::new();
    for n in 0..20 {
        let o = open(&mut world, n);
        for m in 0..3 {
            assert!(world.call("add_line", "anna", vec![o.clone(), Value::Int(m)], None).ok());
        }
        ids.push(o);
    }
    for o in ids.iter().step_by(3) {
        assert!(world.call("shut", "anna", vec![o.clone()], None).ok());
    }
    let again = world.restarted();
    assert_eq!(world.read("orders"), again.read("orders"));
    assert_eq!(world.read("lines"), again.read("lines"));
    assert_eq!(all_lines(&again), 13 * 4);
}

fn per_call(orders: usize, lines: usize, calls: usize) -> f64 {
    let mut world = world_of("", None);
    let mut ids = Vec::with_capacity(orders);
    for _ in 0..orders {
        let o = open(&mut world, 1);
        for _ in 1..lines {
            assert!(world.call("add_line", "anna", vec![o.clone(), Value::Int(1)], None).ok());
        }
        ids.push(o);
    }
    let mut times: Vec<f64> = (0..calls)
        .map(|n| {
            let o = ids[(n * 7919) % ids.len()].clone();
            let start = Instant::now();
            assert!(world.call("add_line", "anna", vec![o, Value::Int(1)], None).ok());
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

// A call in the domain of one order costs that order's lines, not every order's: 10 000 orders of 5 lines against
// 10 orders of 5 lines. Run with --release: `cargo test --release -p skelpy-runtime --test domains -- --ignored`.
#[test]
#[ignore = "a measure: run with --release"]
fn a_call_in_a_domain_costs_its_own_rows() {
    let small = per_call(10, 5, 400);
    let large = per_call(10_000, 5, 400);
    eprintln!("a call in a domain: 10 orders {small:.4} ms, 10 000 orders {large:.4} ms");
    assert!(large / small.max(0.005) < 4.0, "{large} ms against {small} ms");
}

fn per_drop(orders: usize, lines: usize, drops: usize) -> f64 {
    let mut world = world_of("", None);
    let mut ids = Vec::with_capacity(orders);
    for _ in 0..orders {
        let o = open(&mut world, 1);
        for _ in 1..lines {
            assert!(world.call("add_line", "anna", vec![o.clone(), Value::Int(1)], None).ok());
        }
        ids.push(o);
    }
    let mut times: Vec<f64> = (0..drops)
        .map(|n| {
            let o = ids[(n * 7919) % ids.len()].clone();
            let start = Instant::now();
            assert!(world.call("shut", "anna", vec![o], None).ok());
            start.elapsed().as_secs_f64() * 1000.0
        })
        .collect();
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

// An order dropped, and its lines cleared by the clock after it, costs its own lines, not every order's: 10 000 orders
// of 5 lines against 100 orders of 5 lines. Run with --release: `cargo test --release -p skelpy-runtime --test domains
// -- --ignored`.
#[test]
#[ignore = "a measure: run with --release"]
fn an_order_dropped_costs_its_own_lines() {
    let small = per_drop(100, 5, 50);
    let large = per_drop(10_000, 5, 50);
    eprintln!("an order dropped: 100 orders {small:.4} ms, 10 000 orders {large:.4} ms");
    assert!(large / small.max(0.005) < 4.0, "{large} ms against {small} ms");
}
