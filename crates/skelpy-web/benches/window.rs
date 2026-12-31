//! What a window costs, with 10 and with 100 rows of a flow on its screen, the most a flow sends: its screen first
//! drawn from a snapshot, a patch that changes one row drawn, one that moves the last row before all the others, a key
//! typed in an input whose value a condition of each row reads, and a paint when nothing changed. Each is the median of
//! many, the window's work alone, as the page is asked to change, and the least of a few rounds in which the two sizes
//! take turns, so a machine that slows down for a while does not tell as a cost. `cargo bench -p skelpy-web --bench
//! window` prints each, and fails when 100 rows cost more than their bound times 10 rows, which is how a cost that
//! grows where it should not shows up. A part that read nothing that changed is not drawn again, so a patch of one row
//! has a tight bound, the other rows being only seen to be the rows they were, and a paint of nothing the tightest.

use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::{Ids, World};
use skelpy_web::Window;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

const SOURCE: &str = "record Item {
  id: Id
  n: Int
  label: Text
}
view Row(Item) {
  allow anyone
  id
  n
  label
}
shared items: List[Item] = []
export flow rows(items) as Row limit 100 sort n
export pure shown(label: Text, q: Text) -> Bool { q == \"\" or label.contains(q) }
export effect add(n: Int, label: Text) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, n: n, label: label }
}
export effect bump(id: Id) {
  allow anyone
  if items[id] is some(item) {
    items[id] <- Item { id: id, n: item.n + 1, label: item.label }
  }
}
export effect place(id: Id, n: Int) {
  allow anyone
  if items[id] is some(item) {
    items[id] <- Item { id: id, n: n, label: item.label }
  }
}
";

const PAGE: &str = "<skelpy setup screen home>
  import app { rows, shown, bump }
  local q = \"\"
</skelpy>

<template>
  <main>
    <input s-model=\"q\" aria-label=\"find\" />
    <ul>
      <li s-for=\"r in rows key r.id\" :class='if shown(r.label, q) { \"on\" } else { \"off\" }'>
        <span>{r.label}</span> <b>{r.n}</b>
        <button type=\"button\" @click=\"bump(r.id)\">+</button>
      </li>
    </ul>
  </main>
</template>
";

fn world(rows: i64) -> World {
    let dir = std::env::temp_dir().join(format!("skelpy-bench-window-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).unwrap();
    std::fs::write(dir.join("app.sky"), SOURCE).unwrap();
    std::fs::write(dir.join("Page.skyview"), PAGE).unwrap();
    let source = skelpy_core::syntax::lexer::read_source(SOURCE);
    let tree = skelpy_runtime::disk::DiskTree::new(PathBuf::from(&dir));
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let _ = std::fs::remove_dir_all(&dir);
    let mut world = World::new(Arc::new(prog), Ids::Seeded(1));
    world.logs.echo = false;
    world.session("w", None);
    for n in 0..rows {
        let label = Value::text(format!("item {n} of the list"));
        assert!(world.call("add", "w", vec![Value::Int(n), label], None).ok());
    }
    world
}

fn bytes(value: &Value) -> Vec<u8> {
    codec::encode(value).expect("bytes")
}

fn median(mut took: Vec<Duration>) -> Duration {
    took.sort_unstable();
    took[took.len() / 2]
}

// The first element of a tag the window drew.
fn find(ops: &[u8], tag: &str) -> u32 {
    let ops = skelpy_web::ops::read(ops).expect("operations");
    ops.iter()
        .find_map(|op| match op {
            skelpy_web::ops::Op::Element(id, _, made) if made == tag => Some(*id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("a <{tag}>"))
}

#[derive(Clone, Copy)]
struct Costs {
    first: Duration,
    patch: Duration,
    moved: Duration,
    typed: Duration,
    nothing: Duration,
}

impl Costs {
    fn least(self, other: Costs) -> Costs {
        Costs {
            first: self.first.min(other.first),
            patch: self.patch.min(other.patch),
            moved: self.moved.min(other.moved),
            typed: self.typed.min(other.typed),
            nothing: self.nothing.min(other.nothing),
        }
    }
}

const ROUNDS: usize = 5;

fn measure(rows: i64, samples: usize) -> Costs {
    let mut world = world(rows);
    let snapshot = bytes(&world.snapshot("w", true).unwrap());
    let mut first = Vec::new();
    let mut drawn = Vec::new();
    for _ in 0..samples.min(50) {
        let started = Instant::now();
        let mut window = Window::new(&[], "seed");
        window.receive(&snapshot);
        window.paint();
        drawn = window.take_ops();
        first.push(started.elapsed());
    }
    let mut window = Window::new(&[], "seed");
    window.receive(&snapshot);
    window.paint();
    let _ = window.take_ops();
    let input = find(&drawn, "input");
    let ids: Vec<Value> = match world.read("items") {
        Some(Value::List(items)) => items.iter().map(|row| row.field("id").cloned().unwrap()).collect(),
        _ => panic!("items"),
    };
    let mut patch = Vec::new();
    let mut out = Vec::new();
    for i in 0..samples {
        assert!(world.call("bump", "w", vec![ids[i % ids.len()].clone()], None).ok());
        let sent = bytes(&world.snapshot("w", false).unwrap());
        let started = Instant::now();
        window.receive(&sent);
        window.paint();
        window.take_ops_into(&mut out);
        patch.push(started.elapsed());
    }
    let mut typed = Vec::new();
    for i in 0..samples {
        let text = if i % 2 == 0 { "item 1" } else { "item 12" };
        let started = Instant::now();
        window.model(input, text);
        window.take_ops_into(&mut out);
        typed.push(started.elapsed());
    }
    // A paint of nothing is shorter than a clock tells, so a hundred are timed together.
    let mut nothing = Vec::new();
    for _ in 0..samples {
        let started = Instant::now();
        for _ in 0..100 {
            window.paint();
            window.take_ops_into(&mut out);
        }
        nothing.push(started.elapsed() / 100);
    }
    // The row that is last goes before all the others, each time: one row of the page moves, and the others stay.
    let mut order: Vec<Value> = match world.read("items") {
        Some(Value::List(items)) => {
            let mut items: Vec<&Value> = items.iter().collect();
            items.sort_by_key(|row| match row.field("n") {
                Some(Value::Int(n)) => *n,
                _ => 0,
            });
            items.iter().map(|row| row.field("id").cloned().unwrap()).collect()
        }
        _ => panic!("items"),
    };
    let mut moved = Vec::new();
    let mut before = -1;
    for _ in 0..samples {
        order.rotate_right(1);
        assert!(world.call("place", "w", vec![order[0].clone(), Value::Int(before)], None).ok());
        before -= 1;
        let sent = bytes(&world.snapshot("w", false).unwrap());
        let started = Instant::now();
        window.receive(&sent);
        window.paint();
        window.take_ops_into(&mut out);
        moved.push(started.elapsed());
    }
    Costs {
        first: median(first),
        patch: median(patch),
        moved: median(moved),
        typed: median(typed),
        nothing: median(nothing),
    }
}

fn main() {
    let samples = std::env::var("SKELPY_BENCH_SAMPLE").ok().and_then(|n| n.parse().ok()).unwrap_or(200);
    let round = || (measure(10, samples), measure(100, samples));
    let (small, large) = (1..ROUNDS).fold(round(), |(small, large), _| {
        let (few, many) = round();
        (small.least(few), large.least(many))
    });
    let mut failed = false;
    // Where every row is drawn, as a view first drawn is, and as each row is again when what it reads of the window
    // changed, 10 times the rows may cost up to 15 times as much. Where one row changed or moved, the others are not
    // drawn, and 10 times the rows may cost up to 5 times as much. Where nothing changed, no part is looked at, and the
    // rows there are cost nothing.
    for (name, small, large, bound) in [
        ("first drawn", small.first, large.first, 15.0),
        ("a patch of one row", small.patch, large.patch, 5.0),
        ("a row moved first", small.moved, large.moved, 5.0),
        ("a key typed", small.typed, large.typed, 15.0),
        ("a paint of nothing", small.nothing, large.nothing, 3.0),
    ] {
        let ratio = large.as_secs_f64() / small.as_secs_f64();
        let ok = ratio <= bound;
        failed |= !ok;
        println!(
            "{name:<20} 10 rows {:>9.2} µs   100 rows {:>9.2} µs   ×{ratio:.1}{}",
            small.as_secs_f64() * 1e6,
            large.as_secs_f64() * 1e6,
            if ok { "" } else { "  over its bound" }
        );
    }
    if failed {
        std::process::exit(1);
    }
}
