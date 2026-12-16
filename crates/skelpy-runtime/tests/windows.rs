//! The window of a flow over a long collection, which the world reads page by page through an index of the flow's
//! order or of the field its condition names, held to the window read row by row: every row tested, sorted stably,
//! and sliced, as the first build reads it, for orders either way, a condition or none, a scroll, and the last rows.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, World};
use std::sync::Arc;

fn program() -> Arc<Program> {
    let dir = std::env::temp_dir().join(format!("skelpy-windows-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).unwrap();
    std::fs::write(dir.join("app.sky"), SOURCE).unwrap();
    std::fs::write(dir.join("Page.skyview"), PAGE).unwrap();
    let source = skelpy_core::syntax::lexer::read_source(SOURCE);
    let tree = skelpy_runtime::disk::DiskTree::new(dir.clone());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let _ = std::fs::remove_dir_all(&dir);
    Arc::new(prog)
}

const SOURCE: &str = "record Item {
  id: Id
  label: Text
  n: Int
}
view Card(Item) {
  allow anyone
  id
  label
  n
}
shared items: List[Item] = []
export flow by_label(items) as Card limit 7 sort label
export flow by_n_down(items) as Card limit 5 sort n desc
export flow odd(items) as Card limit 6 where n % 3 != 0 sort label
export flow odd_down(items) as Card limit 4 where n % 3 != 0 sort n desc
export flow plain(items) as Card limit 5 where n % 2 == 0
export flow last(items) as Card limit 5 from end
export flow sevens(items) as Card limit 3 where n == 7 sort label desc
effect add(label: Text, n: Int) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, label: label, n: n }
}
effect change(id: Id, label: Text, n: Int) {
  allow anyone
  items[id] <- Item { id: id, label: label, n: n }
}
effect take_out(id: Id) {
  allow anyone
  drop items[id]
}
";

const PAGE: &str = "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <main>
  <p s-for=\"c in app.by_label key c.id\">{c.label}</p>
  <p s-for=\"c in app.by_n_down key c.id\">{c.label}</p>
  <p s-for=\"c in app.odd key c.id\">{c.label}</p>
  <p s-for=\"c in app.odd_down key c.id\">{c.label}</p>
  <p s-for=\"c in app.plain key c.id\">{c.label}</p>
  <p s-for=\"c in app.last key c.id\">{c.label}</p>
  <p s-for=\"c in app.sevens key c.id\">{c.label}</p>
  </main>
</template>
";

// A generator of numbers from a seed, the same on every machine.
struct Seed(u64);

impl Seed {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

const WORDS: [&str; 9] = ["apple", "Apple", "banana", "Éclair", "eclair", "cherry", "zèbre", "Zebra", ""];

fn ids(world: &World) -> Vec<Value> {
    let Some(Value::List(items)) = world.read("items") else { panic!("items") };
    items.iter().map(|row| row.field("id").cloned().unwrap()).collect()
}

// The rows of the collection as the state holds them: each its label and its number.
fn rows(world: &World) -> Vec<(String, i64)> {
    let Some(Value::List(items)) = world.read("items") else { panic!("items") };
    items.iter().map(|row| (field_text(row, "label"), field_int(row, "n"))).collect()
}

fn field_text(row: &Value, name: &str) -> String {
    match row.field(name) {
        Some(Value::Text(text)) => text.to_string(),
        other => panic!("{name}: {other:?}"),
    }
}

fn field_int(row: &Value, name: &str) -> i64 {
    match row.field(name) {
        Some(Value::Int(n)) => *n,
        other => panic!("{name}: {other:?}"),
    }
}

// A flow's window read row by row: every row tested, sorted stably, and sliced from where it starts.
fn expected(
    all: &[(String, i64)],
    keep: impl Fn(i64) -> bool,
    sort: Option<(&str, bool)>,
    limit: usize,
    offset: Option<i64>,
    from_end: bool,
) -> Vec<(String, i64)> {
    use skelpy_core::value::order::compare_for_sort;
    let mut kept: Vec<(String, i64)> = all.iter().filter(|(_, n)| keep(*n)).cloned().collect();
    if let Some((field, desc)) = sort {
        kept.sort_by(|a, b| {
            let value =
                |row: &(String, i64)| if field == "label" { Value::text(row.0.as_str()) } else { Value::Int(row.1) };
            let order = compare_for_sort(Some(&value(a)), Some(&value(b)), &[]);
            if desc { order.reverse() } else { order }
        });
    }
    let last = kept.len().saturating_sub(limit);
    let start = match offset {
        None if from_end => last,
        None => 0,
        Some(at) => usize::try_from(at.max(0)).unwrap().min(last),
    };
    kept.into_iter().skip(start).take(limit).collect()
}

fn shown(snapshot: &Value, flow: &str) -> Vec<(String, i64)> {
    let Some(Value::List(rows)) = snapshot.field("env").and_then(|env| env.field(flow)) else { panic!("{flow}") };
    rows.iter().map(|row| (field_text(row, "label"), field_int(row, "n"))).collect()
}

#[test]
fn a_window_of_a_long_collection_is_the_window_read_row_by_row() {
    let mut world = World::new(program(), Ids::Seeded(3));
    world.logs.echo = false;
    let mut seed = Seed(11);
    let windows = ["w0", "w1", "w2", "w3"];
    let scrolls = [None, Some(0), Some(13), Some(1000)];
    for name in windows {
        world.session(name, None);
    }
    for step in 0..400 {
        let stem = WORDS[usize::try_from(seed.below(9)).unwrap()];
        let label = Value::text(format!("{stem}{}", seed.below(4)));
        let n = Value::Int(i64::try_from(seed.below(12)).unwrap());
        let ids = ids(&world);
        let what = seed.below(10);
        let one = if ids.is_empty() {
            Value::None
        } else {
            ids[usize::try_from(seed.below(u64::try_from(ids.len()).unwrap())).unwrap()].clone()
        };
        let (effect, args) = match what {
            6..=8 if !ids.is_empty() => ("change", vec![one, label, n]),
            9 if !ids.is_empty() => ("take_out", vec![one]),
            _ => ("add", vec![label, n]),
        };
        assert!(world.call(effect, "anna", args, None).ok(), "{effect} at {step}");
        if step % 7 != 0 {
            continue;
        }
        // A scroll is kept where the window was put, which is no further than its last rows.
        for (name, scroll) in windows.iter().zip(scrolls) {
            if let Some(at) = scroll {
                for flow in ["by_label", "by_n_down", "odd", "odd_down", "plain", "last", "sevens"] {
                    world.set_scroll(name, flow, at).unwrap();
                }
            }
        }
        let all = rows(&world);
        let sent: Vec<Value> =
            world.fanout(|world| windows.iter().map(|name| world.snapshot(name, true).unwrap()).collect());
        for ((name, scroll), snapshot) in windows.iter().zip(scrolls).zip(&sent) {
            let check =
                |flow: &str, keep: &dyn Fn(i64) -> bool, sort: Option<(&str, bool)>, limit: usize, from_end: bool| {
                    assert_eq!(
                        shown(snapshot, flow),
                        expected(&all, keep, sort, limit, scroll, from_end),
                        "{flow} of {name} after step {step}, {} rows",
                        all.len()
                    );
                };
            check("by_label", &|_| true, Some(("label", false)), 7, false);
            check("by_n_down", &|_| true, Some(("n", true)), 5, false);
            check("odd", &|n| n % 3 != 0, Some(("label", false)), 6, false);
            check("odd_down", &|n| n % 3 != 0, Some(("n", true)), 4, false);
            check("plain", &|n| n % 2 == 0, None, 5, false);
            check("last", &|_| true, None, 5, true);
            check("sevens", &|n| n == 7, Some(("label", true)), 3, false);
        }
    }
}
