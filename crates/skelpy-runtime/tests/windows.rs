//! The window of a flow over a long collection, which the world reads page by page through an index of the flow's
//! order or of the field its condition names, held to the window read row by row: every row tested, sorted stably,
//! and sliced, as the first build reads it, for orders either way, a condition or none, a scroll, and the last rows.

use skelpy_client::session::{Happened, Session};
use skelpy_core::check::program::Program;
use skelpy_core::log::event::record;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::window::Visit;
use skelpy_runtime::world::{Ids, Outcome, World};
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
  odd: Bool
  part: Option[Text]
}
view Card(Item) {
  allow anyone
  id
  label
  n
  odd
  part
}
shared items: List[Item] = []
export flow by_label(items) as Card limit 7 sort label
export flow by_n_down(items) as Card limit 5 sort n desc
export flow odd(items) as Card limit 6 where n % 3 != 0 sort label
export flow odd_down(items) as Card limit 4 where n % 3 != 0 sort n desc
export flow plain(items) as Card limit 5 where n % 2 == 0
export flow last(items) as Card limit 5 from end
export flow sevens(items) as Card limit 3 where n == 7 sort label desc
export flow ours(items) as Card limit 6 where part == some(\"b\") sort label
export flow ours_last(items) as Card limit 5 from end where part == some(\"b\")
export flow both(items) as Card limit 5 where part == some(\"b\") and n > 2 and odd == true sort n desc
export flow both_last(items) as Card limit 5 from end where n > 2 and part == some(\"b\")
pure made(id: Id, label: Text, n: Int) -> Item {
  Item { id: id, label: label, n: n, odd: n % 2 == 1, part: if n % 4 == 0 { none } else if n % 4 == 1 { some(\"a\") } else { some(\"b\") } }
}
effect add(label: Text, n: Int) {
  allow anyone
  let id = Id.new()
  items[id] <- made(id, label, n)
}
effect change(id: Id, label: Text, n: Int) {
  allow anyone
  items[id] <- made(id, label, n)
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
  <p s-for=\"c in app.ours key c.id\">{c.label}</p>
  <p s-for=\"c in app.ours_last key c.id\">{c.label}</p>
  <p s-for=\"c in app.both key c.id\">{c.label}</p>
  <p s-for=\"c in app.both_last key c.id\">{c.label}</p>
  <p>{app.by_label.sum(|c| c.n)} {app.ours.count()} {app.both.sum(|c| c.n * c.n)}</p>
  <p s-if=\"app.odd.mean(|c| c.n * 100) is some(m)\">{m}</p>
  <p>{app.plain.count(|c| c.n > 4)}</p>
  </main>
</template>
";

const SHOWN: [&str; 11] =
    ["by_label", "by_n_down", "odd", "odd_down", "plain", "last", "sevens", "ours", "ours_last", "both", "both_last"];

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

// What a patch says changed of a name: nothing when it says nothing changed, which it says by leaving it out.
fn changed<'a>(patch: &'a Value, name: &str) -> Option<&'a Value> {
    patch.field("changed")?.field(name)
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
                for flow in SHOWN {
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
            // Those a plan finds, of a condition that is the plan alone, and of one with another plan and more.
            let ours = |n: i64| n % 4 > 1;
            check("ours", &ours, Some(("label", false)), 6, false);
            check("ours_last", &ours, None, 5, true);
            check("both", &|n| ours(n) && n > 2 && n % 2 == 1, Some(("n", true)), 5, false);
            check("both_last", &|n| ours(n) && n > 2, None, 5, true);
            // The totals follow the rows that changed, and are what every row gives.
            let of =
                |keep: &dyn Fn(i64) -> bool| -> Vec<i64> { all.iter().map(|(_, n)| *n).filter(|n| keep(*n)).collect() };
            let odd = of(&|n| n % 3 != 0);
            let totals = [
                ("by_label#Page.1", of(&|_| true).iter().sum()),
                ("ours#Page.2", i64::try_from(of(&ours).len()).unwrap()),
                ("both#Page.3", of(&|n| ours(n) && n > 2 && n % 2 == 1).iter().map(|n| n * n).sum()),
                ("plain#Page.5", i64::try_from(of(&|n| n % 2 == 0 && n > 4).len()).unwrap()),
            ];
            let env = snapshot.field("env").expect("the names of a window");
            for (name, total) in totals {
                assert_eq!(env.field(name), Some(&Value::Int(total)), "{name} after step {step}");
            }
            // A mean is the whole number nearest to it, so its sum is within half of one for each.
            let mean = match env.field("odd#Page.4") {
                Some(Value::Some(mean)) => match **mean {
                    Value::Int(mean) => mean,
                    _ => panic!("a mean of whole numbers is one: {mean:?}"),
                },
                other => panic!("there is a mean of {odd:?}: {other:?}"),
            };
            let many = i64::try_from(odd.len()).unwrap();
            assert!((mean * many - odd.iter().sum::<i64>() * 100).abs() * 2 <= many, "{mean} of {odd:?}");
        }
    }
}

// What a window is sent of its flows, held to what it is to hold: windows that keep their flows as a browser does,
// each patch's deltas applied, are held after every step to the flows a twin world, sent the same, shows its own
// windows whole. Commits sent to every window at once, a value typed that one flow reads, and scrolls.

fn compiled(name: &str, app: &str, page: &str) -> Arc<Program> {
    compiled_views(name, app, &[("Page", page)])
}

// A program with views, each named without what its file ends in; a name with a dot in it is a file a view imports.
fn compiled_views(name: &str, app: &str, views: &[(&str, &str)]) -> Arc<Program> {
    // A folder of its own for each program, as the tests run at once.
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("skelpy-windows-{name}-{}-{made}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).unwrap();
    std::fs::write(dir.join("app.sky"), app).unwrap();
    for (view, text) in views {
        let file = if view.contains('.') { (*view).to_string() } else { format!("{view}.skyview") };
        std::fs::write(dir.join(file), text).unwrap();
    }
    let source = skelpy_core::syntax::lexer::read_source(app);
    let tree = skelpy_runtime::disk::DiskTree::new(dir.clone());
    let prog = match skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0 {
        Ok(prog) => prog,
        Err(skelpy_core::package::Failure::Mistake(err)) => panic!("it compiles: {} {:?}", err.reason, err.help),
        Err(skelpy_core::package::Failure::Said(said)) => panic!("it compiles: {said}"),
    };
    let _ = std::fs::remove_dir_all(&dir);
    Arc::new(prog)
}

const KEPT: &str = "record Item {
  id: Id
  n: Int
  tag: Text
}
view Card(Item) {
  allow anyone
  id
  n
  tag
}
shared items: List[Item] = []
export flow up(items) as Card limit 30 sort n
export flow down(items) as Card limit 30 sort n desc
export flow tagged(items, q: Text) as Card limit 20 where tag == q sort n
export flow recent(items) as Card limit 15 from end
effect add(n: Int, tag: Text) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, n: n, tag: tag }
}
effect bump(id: Id, n: Int) {
  allow anyone
  if items[id] is some(held) {
    items[id].n <- n
  }
}
effect take_out(id: Id) {
  allow anyone
  drop items[id]
}
";

const KEPT_PAGE: &str = "<skelpy setup screen home>
  import app
  local q = \"a\"
  local note = \"\"
</skelpy>

<template>
  <main>
  <label>Tag <input s-model=\"q\" /></label>
  <label>Note <input s-model=\"note\" /></label>
  <p>{note}</p>
  <div s-scroll=\"app.up\"><p s-for=\"c in app.up key c.id\">{c.n}</p></div>
  <div s-scroll=\"app.down\"><p s-for=\"c in app.down key c.id\">{c.n}</p></div>
  <div s-scroll=\"app.tagged\"><p s-for=\"c in app.tagged(q) key c.id\">{c.n}</p></div>
  <div s-scroll=\"app.recent\"><p s-for=\"c in app.recent key c.id\">{c.n}</p></div>
  </main>
</template>
";

const FLOWS: [&str; 4] = ["up", "down", "tagged", "recent"];

// What a window holds of its flows, as a browser keeps them from what it is sent.
#[derive(Default)]
struct Held(std::collections::HashMap<String, Value>, usize);

impl Held {
    fn take(&mut self, frame: &Value) {
        let (k, values) = match frame.field("k") {
            Some(Value::Text(k)) if &**k == "snap" => ("snap", frame.field("env")),
            _ => ("patch", frame.field("changed")),
        };
        if k == "snap" {
            self.0.clear();
        }
        for flow in FLOWS {
            let Some(value) = values.and_then(|values| values.field(flow)) else { continue };
            self.1 += usize::from(value.field("place").is_some() || value.field("order").is_some());
            let next = if is_delta(value) { apply_delta(&self.0[flow], value).unwrap() } else { value.clone() };
            self.0.insert(flow.to_string(), next);
        }
    }
}

use skelpy_core::value::delta::{apply_delta, is_delta};

#[test]
fn a_window_that_applies_what_it_is_sent_holds_its_flows_as_they_are() {
    let prog = compiled("kept", KEPT, KEPT_PAGE);
    let (mut world, mut twin) = (World::new(prog.clone(), Ids::Seeded(5)), World::new(prog, Ids::Seeded(5)));
    world.logs.echo = false;
    twin.logs.echo = false;
    let windows = ["w0", "w1", "w2", "w3", "w4"];
    let mut held: Vec<Held> = windows.iter().map(|_| Held::default()).collect();
    for (at, name) in windows.iter().enumerate() {
        world.session(name, None);
        twin.session(name, None);
        held[at].take(&world.snapshot(name, true).unwrap());
    }
    let tags = ["a", "b", "c"];
    let mut seed = Seed(7);
    for step in 0..1500 {
        let ids = ids(&world);
        let what = seed.below(12);
        let one = usize::try_from(seed.below(windows.len() as u64)).unwrap();
        let commit = |world: &mut World, effect: &str, args: Vec<Value>| {
            assert!(world.call(effect, "w0", args, None).ok(), "{effect} at step {step}");
        };
        match what {
            0..=3 => {
                let args = vec![
                    Value::Int(i64::try_from(seed.below(200)).unwrap()),
                    Value::text(tags[usize::try_from(seed.below(3)).unwrap()]),
                ];
                commit(&mut world, "add", args.clone());
                commit(&mut twin, "add", args);
            }
            4 | 5 if !ids.is_empty() => {
                let id = ids[usize::try_from(seed.below(ids.len() as u64)).unwrap()].clone();
                let args = vec![id, Value::Int(i64::try_from(seed.below(200)).unwrap())];
                commit(&mut world, "bump", args.clone());
                commit(&mut twin, "bump", args);
            }
            6 if !ids.is_empty() => {
                let id = ids[usize::try_from(seed.below(ids.len() as u64)).unwrap()].clone();
                commit(&mut world, "take_out", vec![id.clone()]);
                commit(&mut twin, "take_out", vec![id]);
            }
            7 | 8 => {
                // A value typed, which one flow reads, or none.
                let (local, value) = if what == 7 {
                    ("q", Value::text(tags[usize::try_from(seed.below(3)).unwrap()]))
                } else {
                    ("note", Value::text(format!("n{step}")))
                };
                world.set_local(windows[one], local, value.clone());
                twin.set_local(windows[one], local, value);
                let patch = world.snapshot(windows[one], false).unwrap();
                if local == "note" {
                    let changed = patch.field("changed").unwrap();
                    assert!(FLOWS.iter().all(|flow| changed.field(flow).is_none()), "a note typed sent a flow");
                }
                held[one].take(&patch);
                continue;
            }
            _ => {
                let flow = FLOWS[usize::try_from(seed.below(4)).unwrap()];
                let offset = i64::try_from(seed.below(60)).unwrap();
                world.set_scroll(windows[one], flow, offset).unwrap();
                twin.set_scroll(windows[one], flow, offset).unwrap();
                held[one].take(&world.snapshot(windows[one], false).unwrap());
                continue;
            }
        }
        // A commit is sent to every window at once, as a server sends it.
        world.fanout(|world| {
            for (at, name) in windows.iter().enumerate() {
                held[at].take(&world.snapshot(name, false).unwrap());
            }
        });
        if step % 7 == 0 {
            for (at, name) in windows.iter().enumerate() {
                let whole = twin.snapshot(name, true).unwrap();
                for flow in FLOWS {
                    let expected = whole.field("env").and_then(|env| env.field(flow));
                    assert_eq!(held[at].0.get(flow), expected, "{name} holds {flow} otherwise at step {step}");
                }
            }
        }
    }
    // Rows were put elsewhere than a window keeps them, many times.
    assert!(held.iter().map(|held| held.1).sum::<usize>() > 100);
}

// Two flows of 1000 rows over one collection, and a value the window types into that no flow reads.
fn two_flows(limit: i64) -> String {
    format!(
        "record Item {{
  id: Id
  n: Int
  label: Text
}}
view Card(Item) {{
  allow anyone
  id
  n
  label
}}
shared items: List[Item] = []
export flow up(items) as Card limit {limit} sort n
export flow down(items) as Card limit {limit} sort n desc
effect add(n: Int) {{
  allow anyone
  let id = Id.new()
  items[id] <- Item {{ id: id, n: n, label: \"a label of a row of the list\" }}
}}
"
    )
}

const TWO_PAGE: &str = "<skelpy setup screen home>
  import app
  local q = \"\"
</skelpy>

<template>
  <main>
  <label>Search <input s-model=\"q\" /></label>
  <p>{q}</p>
  <div s-scroll=\"app.up\"><p s-for=\"c in app.up key c.id\">{c.n} {c.label}</p></div>
  <div s-scroll=\"app.down\"><p s-for=\"c in app.down key c.id\">{c.n} {c.label}</p></div>
  </main>
</template>
";

fn filled(limit: i64, rows: i64) -> World {
    let mut world = World::new(compiled(&format!("two-{limit}"), &two_flows(limit), TWO_PAGE), Ids::Seeded(3));
    world.logs.echo = false;
    world.session("anna", None);
    for n in 0..rows {
        assert!(world.call("add", "anna", vec![Value::Int(n)], None).ok(), "add {n}");
    }
    world.snapshot("anna", true).expect("a snapshot");
    world
}

fn bytes(value: &Value) -> usize {
    skelpy_core::value::codec::size(value).unwrap_or(usize::MAX)
}

// What a patch carries of a flow: none, a delta, or the rows whole.
fn carried(patch: &Value, flow: &str) -> Option<usize> {
    patch.field("changed").and_then(|changed| changed.field(flow)).map(bytes)
}

// A key typed into a value no flow reads sends that value, and no flow: with two flows of 1000 rows, each key typed
// sent 168 KB, every row of both.
#[test]
fn typing_into_a_value_no_flow_reads_sends_no_flow() {
    let mut world = filled(1000, 1500);
    world.set_local("anna", "q", Value::text("a"));
    let patch = world.snapshot("anna", false).expect("a patch");
    assert_eq!((carried(&patch, "up"), carried(&patch, "down")), (None, None), "{} bytes", bytes(&patch));
    assert!(bytes(&patch) < 512, "{} bytes", bytes(&patch));
}

// A scroll of one flow by a row sends that flow's delta, a row gone and one come, and not the other flow.
#[test]
fn scrolling_one_flow_by_a_row_sends_that_flow_alone_as_a_delta() {
    let mut world = filled(1000, 1500);
    world.set_scroll("anna", "up", 1).expect("a scroll");
    let patch = world.snapshot("anna", false).expect("a patch");
    assert_eq!(carried(&patch, "down"), None);
    let up = patch.field("changed").and_then(|changed| changed.field("up")).expect("up is sent");
    assert!(is_delta(up));
    assert_eq!((up.field("drop").unwrap().items().len(), up.field("upsert").unwrap().items().len()), (1, 1));
    assert!(bytes(&patch) < 1024, "{} bytes", bytes(&patch));
}

// A row that comes first in a window of 1000 rows sends that row and its place, not the key of every row: 37 479
// bytes before, as many as the window's rows, where a window of 100 was sent 4 179.
#[test]
fn a_row_put_first_in_a_window_of_a_thousand_rows_sends_as_many_bytes_as_in_one_of_a_hundred() {
    let mut sizes = Vec::new();
    for limit in [100, 1000] {
        let mut world = filled(limit, 3000);
        // A row that goes first in `down` and past the end of `up`.
        assert!(world.call("add", "anna", vec![Value::Int(10_000)], None).ok());
        let patch = world.snapshot("anna", false).unwrap();
        let down = patch.field("changed").and_then(|changed| changed.field("down")).expect("down is sent");
        assert_eq!(down.field("at").map(|at| at.items().to_vec()), Some(vec![Value::Int(0)]));
        assert_eq!(down.field("order"), None);
        sizes.push(bytes(&patch));
    }
    assert_eq!(sizes[0], sizes[1], "a patch of one row to windows of 100 and 1000 rows");
    assert!(sizes[1] < 1024, "{} bytes", sizes[1]);
}

// A commit of one row costs a window of 1000 rows less than ten times one of 100: the rows its view showed before are
// taken as they were, and its delta compares them where they are. The two are measured in turn, so what else the machine
// does slows both, and the least time of each is what that work leaves out.
#[test]
fn a_commit_and_its_patch_to_a_window_of_a_thousand_rows_cost_less_than_ten_of_one_of_a_hundred() {
    const CALLS: u32 = 10;
    let mut worlds = [100, 1000].map(|limit| filled(limit, 3000));
    let mut least = [std::time::Duration::MAX; 2];
    let mut n = 10_000;
    for _ in 0..15 {
        for (world, least) in worlds.iter_mut().zip(&mut least) {
            let started = std::time::Instant::now();
            for _ in 0..CALLS {
                n += 1;
                assert!(world.call("add", "anna", vec![Value::Int(n)], None).ok());
                std::hint::black_box(world.snapshot("anna", false).expect("a patch"));
            }
            *least = (*least).min(started.elapsed() / CALLS);
        }
    }
    assert!(least[1] < least[0] * 10, "1000 rows {:?}, 100 rows {:?}", least[1], least[0]);
}

// A window that connects again on a new socket holds what it drew and is sent what changed since: of a flow the server
// sent it nothing of yet, the rows whole, and not nothing.
#[test]
fn a_window_sent_no_rows_of_a_flow_yet_is_sent_them_whole() {
    let mut world = filled(100, 10);
    let drawn = world.seq();
    world.session("again", None);
    world.set_local("again", "q", Value::text("a"));
    world.reconnect("again", drawn).unwrap();
    assert!(world.call("add", "anna", vec![Value::Int(5)], None).ok());
    let patch = world.snapshot("again", false).unwrap();
    let up = patch.field("changed").and_then(|changed| changed.field("up")).expect("up is sent");
    assert!(!is_delta(up) && up.items().len() == 11, "{}", up.show());
}

const SLOTS: &str = "record Slot {
  id: Id
  title: Text
  on: Text
  owner: Id
}
export view Row(Slot) {
  allow anyone
  id
  title
  on
}
export shared slots: List[Slot] = []
export flow by_day(slots, day: Text) as Row limit 50 where on == day sort title
export flow all(slots) as Row limit 5 sort title
export flow mine(slots) as Row limit 5 where owner == caller sort title
export effect put(title: Text, day: Text) {
  allow anyone
  let id = Id.new()
  slots[id] <- Slot { id: id, title: title, on: day, owner: caller }
}
export effect take_out(id: Id) {
  allow anyone
  drop slots[id]
}
export effect name_it(text: Text) {
  allow anyone
  q = text
}
export shared rung = 0
export effect ring() {
  allow anyone
  rung <- rung + 1
}
";

// The titles of the rows a window was sent under each name.
fn titles(env: &Value, name: &str) -> Option<Vec<String>> {
    env.field(name).map(|rows| rows.items().iter().map(|row| field_text(row, "title")).collect())
}

fn page(body: &str) -> String {
    format!(
        "<skelpy setup screen home>\n  import app\n  local q = \"\"\n  presence typing = false\n</skelpy>\n\n<template>\n  <main>\n{body}\n  </main>\n</template>\n"
    )
}

fn puts(world: &mut World, rows: &[(&str, &str)]) {
    for (title, day) in rows {
        assert!(world.call("put", "w", vec![Value::text(*title), Value::text(*day)], None).ok());
    }
}

// A window that has the modules of its screens draws from them: a screen it is sent whole says its values, and neither
// its nodes nor the pures it runs, until it arrives again and does not say so.
#[test]
fn a_window_that_has_the_modules_of_its_screens_is_sent_no_nodes_and_no_pures() {
    let body = "    <p s-for=\"r in app.by_day('mon') key r.id\">{r.title}</p>";
    let mut world = World::new(compiled("modules", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    puts(&mut world, &[("a", "mon")]);
    // What a frame says besides: each name, with the bytes of what it says of it.
    let besides = |frame: &Value| -> Vec<(String, Vec<u8>)> {
        let Value::Rec(said) = frame else { panic!("{frame:?}") };
        let rest = said.iter().filter(|(name, _)| !matches!(&***name, "ui" | "pures"));
        rest.map(|(name, value)| (name.to_string(), skelpy_core::value::codec::encode(value).unwrap())).collect()
    };
    let whole = world.snapshot("w", true).unwrap();
    assert!(whole.field("ui").is_some() && whole.field("pures").is_some(), "{whole:?}");
    world.arrive("w", false);
    world.has_modules("w");
    let values = world.snapshot("w", true).unwrap();
    assert!(values.field("ui").is_none() && values.field("pures").is_none(), "{values:?}");
    assert_eq!(besides(&values), besides(&whole), "and all it says besides is what the other is sent");
    let again = world.snapshot("w", true).unwrap();
    assert!(again.field("ui").is_none() && again.field("pures").is_none(), "as is each it is sent after: {again:?}");
    world.arrive("w", false);
    assert!(world.snapshot("w", true).unwrap().field("ui").is_some(), "a window that arrives says it each time");
}

const CRATES: &str = "export record Crate {
  size: Int
  weight: Int
}
migrate Crate 1 -> 2 (size: Int) { Crate { size: size, weight: 0 } }
export record Barrel { litres: Int, oak: Bool }
migrate Barrel 1 -> 2 (pints: Int) { litres: pints / 2 }
migrate Barrel 2 -> 3 { oak: true }
export record Sack { kilos: Int, tied: Bool }
migrate Sack 1 -> 2 (kilos: Int) { Sack { kilos: kilos, tied: false } }
export record Load { sacks: List[Sack] }
export record Ship { crew: Int, sails: Int }
migrate Ship 1 -> 2 (crew: Int) { Ship { crew: crew, sails: 1 } }
export record Box { side: Int }
export shared ship = Ship { crew: 2, sails: 3 }
export shared said = \"\"
pure barrel(litres: Int) -> Barrel { Barrel { litres: litres, oak: false } }
export pure two(litres: Int) -> List[Barrel] { [barrel(litres), barrel(litres + 1)] }
export effect keep(crate: Crate, box: Box) {
  allow anyone
  said <- \"{crate.size} {box.side}\"
}
";

// A window that draws a screen itself makes the records its expressions write, and is told the version of each that is
// not at its first: of one an event writes, of one a pure makes that another pure calls, and of one inside what JSON is
// read as. It is not told one the screen only reads, nor one at its first version, and a window that has the modules
// is told none, since they say it.
#[test]
fn a_window_is_told_the_version_of_each_record_its_screen_makes() {
    let body = "    <p>{app.ship.sails} {app.two(3).length()}</p>\n    <b s-if=\"Json.read[app.Load](app.said) is ok(load)\">{load.sacks.length()}</b>\n    <button type=\"button\" @click=\"app.keep(app.Crate { size: 1, weight: 2 }, app.Box { side: 1 })\">keep</button>";
    let mut world = World::new(compiled("told-versions", CRATES, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    let whole = world.snapshot("w", true).unwrap();
    let versions = |of: &[(&str, i64)]| {
        Some(record(of.iter().map(|(name, version)| (*name, Value::Int(*version))).collect::<Vec<_>>()))
    };
    let told = versions(&[("Barrel", 3), ("Crate", 2), ("Sack", 2)]);
    assert_eq!(whole.field("versions").cloned(), told);
    assert_eq!(world.screen_payload("Page").field("versions").cloned(), told, "as what is asked of the screen alone");
    // A client reads it, and no longer once it is sent a screen that makes none.
    let mut client = Session::new(b"", "seed");
    client.receive(&codec::encode(&whole).unwrap());
    assert_eq!(client.versions, [("Barrel", 3), ("Crate", 2), ("Sack", 2)].map(|(name, of)| (name.into(), of)).into());
    world.arrive("w", false);
    world.has_modules("w");
    assert_eq!(world.snapshot("w", true).unwrap().field("versions"), None);
    let mut world = World::new(compiled("no-versions", CRATES, &page("    <p>{app.ship.sails}</p>")), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    let whole = world.snapshot("w", true).unwrap();
    assert_eq!(whole.field("versions"), None, "a screen that makes no such record says nothing of it");
    client.receive(&codec::encode(&whole).unwrap());
    assert!(client.versions.is_empty());
    // What a widget gives is made in the window too: a record of its event, and one inside another.
    let picker = "<skelpy setup screen home>\n  import app { Box, Load, ship }\n  import widget Picker from \"picker.js\" {\n    on pick(load: Load, box: Box)\n  }\n  local held = 0\n</skelpy>\n\n<template>\n  <main>\n    <Picker @pick=\"held = load.sacks.length() + box.side\" />\n    <p>{ship.sails} {held}</p>\n  </main>\n</template>\n";
    let mut world =
        World::new(compiled_views("widget-versions", CRATES, &[("Page", picker), ("picker.js", "")]), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    assert_eq!(world.snapshot("w", true).unwrap().field("versions").cloned(), versions(&[("Sack", 2)]));
}

#[test]
fn a_flow_drawn_with_other_arguments_has_rows_of_its_own_for_each() {
    let body = "    <p s-for=\"r in app.by_day('mon') key r.id\">{r.title}</p>\n    <p s-for=\"r in app.by_day('tue') key r.id\">{r.title}</p>\n    <b s-for=\"r in app.by_day('mon') key r.id\">{r.title}</b>\n";
    let mut world = World::new(compiled("twice", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    puts(&mut world, &[("a", "mon"), ("b", "tue")]);
    let sent = world.snapshot("w", true).unwrap();
    let env = sent.field("env").unwrap();
    assert_eq!(titles(env, "by_day"), Some(vec!["a".into()]));
    assert_eq!(titles(env, "by_day@2"), Some(vec!["b".into()]));
    // The same arguments are the same rows, and a change is sent of the rows it reached.
    assert_eq!(titles(env, "by_day@3"), None);
    puts(&mut world, &[("c", "tue")]);
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert!(changed.field("by_day").is_none() && changed.field("by_day@2").is_some(), "{changed:?}");
}

#[test]
fn a_flow_drawn_in_each_row_of_another_has_the_rows_of_each_and_lets_go_of_those_of_a_row_that_goes() {
    use skelpy_core::wire::rows_name;
    let body = "    <ul><li s-for=\"o in app.all key o.id\">{o.title}<b s-for=\"r in app.by_day(o.on) key r.id\">{r.title}</b></li></ul>\n";
    let mut world = World::new(compiled("inside", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    puts(&mut world, &[("a", "mon"), ("b", "tue"), ("c", "tue")]);
    let (mon, tue) = (rows_name("by_day", &[Value::text("mon")]), rows_name("by_day", &[Value::text("tue")]));
    let sent = world.snapshot("w", true).unwrap();
    let env = sent.field("env").unwrap();
    assert_eq!(titles(env, &mon), Some(vec!["a".into()]));
    assert_eq!(titles(env, &tue), Some(vec!["b".into(), "c".into()]));
    // A window that scrolls the rows of one row moves those alone.
    world.set_scroll("w", &tue, 1).unwrap();
    let patch = world.snapshot("w", false).unwrap();
    assert!(changed(&patch, &mon).is_none());
    let gone = world.read("slots").unwrap().items().iter().next().unwrap().field("id").unwrap().clone();
    assert!(world.call("take_out", "w", vec![gone], None).ok());
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert_eq!(changed.field(&mon), Some(&Value::None));
    assert!(changed.field(&tue).is_none());
}

#[test]
fn a_window_that_reads_its_own_rows_in_a_value_alone_is_not_sent_another_s() {
    let body = "    <p s-if=\"app.mine.first() is some(r)\">{r.title}</p>\n";
    let mut world = World::new(compiled("mine", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    for name in ["w", "x"] {
        world.session(name, None);
        world.snapshot(name, true).unwrap();
    }
    puts(&mut world, &[("a", "mon")]);
    let sent = world.fanout(|world| ["w", "x"].map(|name| world.snapshot(name, false).unwrap()));
    assert!(changed(&sent[0], "mine").is_some());
    assert!(changed(&sent[1], "mine").is_none(), "{:?}", sent[1]);
}

// A window says what it likes of where it goes: too few arguments, too many, and one of another kind open nothing, as
// an address that says them opens nothing, and the window stays where it is.
#[test]
fn a_window_goes_only_where_what_it_says_is_what_the_screen_takes() {
    let app = "export enum Side { Left, Right }\n";
    let home = "<skelpy setup screen home>\n</skelpy>\n<template>\n  <main>home</main>\n</template>\n";
    let room = "<skelpy setup screen>
  import app
  params(room: Text, seats: Int, side: app.Side)
  allow seats + 1 > 0 and room.length() > 0
  local next = seats + 1
</skelpy>
<template>
  <main>{room} {next}</main>
</template>
";
    let mut world = World::new(compiled_views("goes", app, &[("Home", home), ("Room", room)]), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    let (room, seats, side) = (Value::text("9"), Value::Int(4), Value::Tag("Left".into()));
    let wrong = [
        vec![],
        vec![room.clone()],
        vec![room.clone(), seats.clone()],
        vec![room.clone(), seats.clone(), side.clone(), Value::Int(1)],
        vec![seats.clone(), seats.clone(), side.clone()],
        vec![room.clone(), room.clone(), side.clone()],
        vec![room.clone(), seats.clone(), Value::Tag("Up".into())],
        vec![Value::List(Vec::new().into()), seats.clone(), side.clone()],
        vec![Value::None, seats.clone(), side.clone()],
        vec![Value::Forgotten, seats.clone(), side.clone()],
        vec![Value::Sealed, seats.clone(), side.clone()],
    ];
    for args in wrong {
        let said = format!("{args:?}");
        assert!(!world.opens("w", "Room", args, None).expect(&said), "{said}");
        assert_eq!(world.screen_name("w"), "Home", "{said}");
        assert_eq!(world.behind("w"), 0, "{said}");
    }
    assert!(!world.opens("w", "Home", vec![Value::Int(1)], None).unwrap());
    assert!(!world.opens("w", "Nowhere", Vec::new(), None).unwrap());
    assert!(world.opens("w", "Room", vec![room, seats, side], None).unwrap());
    assert_eq!(world.screen_name("w"), "Room");
}

// What a screen keeps starts on the server, from what the window that comes to it may read: the arguments of the screen,
// its person, a shared value as it is by then, what is kept before it, and of a person's value only that person's.
#[test]
fn what_a_screen_keeps_starts_from_what_its_window_may_read() {
    let app = "export record Boss { id: Id, name: Text, personal phone of id: Text }
export shared boss: Option[Boss] = none
export shared seats = 2
export pure left(asked: Int) -> Int { seats - asked }
effect take(phone: Text) {
  allow anyone
  boss <- some(Boss { id: caller, name: \"Anna\", phone: phone })
  seats <- seats + 10
}
";
    let home = "<skelpy setup screen home>\n</skelpy>\n<template>\n  <main>home</main>\n</template>\n";
    let room = "<skelpy setup screen>
  import app
  params(room: Text)
  local title = \"Room {room}\"
  local me = caller
  local asked = 1
  local free = app.left(asked)
  local phone = if app.boss is some(one) { one.phone } else { \"none\" }
  presence at = free * 2
</skelpy>
<template>
  <main>{title} {me} {free} {phone} {at}</main>
</template>
";
    let mut world = World::new(compiled_views("starts", app, &[("Home", home), ("Room", room)]), Ids::Seeded(5));
    world.logs.echo = false;
    let come = |world: &mut World, name: &str| -> [Value; 5] {
        assert!(world.go(name, "Room", vec![Value::text("9")], true, None).unwrap());
        let sent = world.snapshot(name, true).unwrap();
        ["title", "me", "free", "phone", "at"].map(|one| sent.field("env").unwrap().field(one).unwrap().clone())
    };
    let (anna, bruno) = (world.session("anna", None), world.session("bruno", None));
    let first = [Value::text("Room 9"), anna.clone(), Value::Int(1), Value::text("none"), Value::Int(2)];
    assert_eq!(come(&mut world, "anna"), first);
    assert!(world.call("take", "anna", vec![Value::text("333")], None).ok());
    // What it keeps is its own from then on, and does not follow what it started from: it is not told it again.
    let kept = world.snapshot("anna", true).unwrap();
    assert_eq!(["free", "at"].map(|one| kept.field("env").unwrap().field(one)), [None, Some(&Value::Int(2))]);
    let [title, me, free, phone, at] = come(&mut world, "anna");
    assert_eq!([title, me, free, at], [Value::text("Room 9"), anna, Value::Int(11), Value::Int(22)]);
    assert_eq!(phone.reveal(), &Value::text("333"));
    let theirs = come(&mut world, "bruno");
    assert_eq!(theirs[1], bruno);
    assert_eq!(theirs[3], Value::Sealed);
    assert!(!format!("{:?}", world.snapshot("bruno", true).unwrap()).contains("333"));
}

// Under `skelpy dev` a patch says what each value was before the change. Of a change that forgot a person, what it
// says is cleared of them as the state is, for their own window too; and no value is kept to say it from where no
// cause is said.
#[test]
fn what_a_change_wrote_over_is_cleared_of_the_people_it_forgot_and_kept_under_dev_alone() {
    let app = "export record Boss { id: Id, name: Text, personal phone of id: Text }
export shared boss: Option[Boss] = none
export shared seats = 2
effect take(phone: Text) {
  allow anyone
  boss <- some(Boss { id: caller, name: \"Anna\", phone: phone })
}
effect leave() {
  allow anyone
  boss <- none
  seats <- seats + 1
  forget caller
}
";
    let body = "    <p>{if app.boss is some(one) { one.phone } else { \"none\" }} {app.seats}</p>\n";
    let mut world = World::new(compiled("before", app, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.dev.causes = true;
    for name in ["anna", "bruno"] {
        world.session(name, None);
        world.snapshot(name, true).unwrap();
    }
    // What a patch says each value was and is, by its name, and the patch as it is written.
    let said = |world: &mut World, name: &str| -> (Vec<(String, Value, Value)>, String) {
        let patch = world.snapshot(name, false).unwrap();
        let changes = patch.field("cause").unwrap().field("changes").unwrap().items();
        let of = |change: &Value, side: &str| change.field(side).unwrap().clone();
        let each = changes.iter().map(|change| (field_text(change, "name"), of(change, "before"), of(change, "after")));
        (each.collect(), format!("{patch:?}"))
    };
    let phone = |boss: &Value| match boss {
        Value::Some(boss) => boss.field("phone").cloned(),
        _ => None,
    };
    assert!(world.call("take", "anna", vec![Value::text("333-4455")], None).ok());
    let (hers, _) = said(&mut world, "anna");
    let [(name, Value::None, after)] = &hers[..] else { panic!("{hers:?}") };
    assert_eq!((name.as_str(), phone(after).unwrap().reveal()), ("boss", &Value::text("333-4455")));
    let (theirs, written) = said(&mut world, "bruno");
    assert!(phone(&theirs[0].2) == Some(Value::Sealed) && !written.contains("333-4455"), "{written}");
    // The change that forgets her wrote over her phone: it is said forgotten, to her window as to any other.
    assert!(world.call("leave", "anna", Vec::new(), None).ok());
    for window in ["anna", "bruno"] {
        let (changes, written) = said(&mut world, window);
        let [(boss, before, Value::None), (seats, Value::Int(2), Value::Int(3))] = &changes[..] else {
            panic!("{window}: {changes:?}")
        };
        assert_eq!((boss.as_str(), seats.as_str()), ("boss", "seats"), "{window}");
        assert_eq!(phone(before), Some(Value::Forgotten), "{window}");
        assert!(!written.contains("333-4455"), "{window}: {written}");
    }
    // Where no cause is said, nothing is kept to say one from: a window told of a cause again is told of none of the
    // values that change wrote over.
    world.dev.causes = false;
    assert!(world.call("take", "bruno", vec![Value::text("555-0101")], None).ok());
    world.dev.causes = true;
    assert_eq!(said(&mut world, "bruno").0, []);
}

// A forget clears a collection where it is: by then nothing holds its rows but the state, neither what the windows
// were shown of them nor what is kept of the last change. So no row moves in memory, a person's own as little as the
// others, whether the person's rows are found one by one or every row is looked at.
#[test]
fn a_forget_clears_the_rows_of_a_collection_where_they_are() {
    let app = "record Note { id: Id, owner: Id, title: Text, personal body of owner: Text }
view Line(Note) { allow anyone id title body }
shared notes: List[Note] = []
export flow lines(notes) as Line limit 9 sort title
effect write(title: Text, body: Text) {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, owner: caller, title: title, body: body }
}
effect leave() {
  allow anyone
  forget caller
}
";
    let body = "    <i s-for=\"n in app.lines key n.id\">{n.title} {n.body}</i>\n";
    let mut world = World::new(compiled("in-place", app, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    let people = ["anna", "bruno", "carla"];
    for name in people {
        world.session(name, None);
        world.snapshot(name, true).unwrap();
    }
    // Two rows of two hundred are the first person's, and half of the others the second's.
    let of = |n: usize| if n == 50 || n == 150 { "anna" } else { people[1 + n % 2] };
    for n in 0..200 {
        assert!(world.call("write", of(n), vec![Value::text(format!("t{n:03}")), Value::text("a line")], None).ok());
    }
    for name in people {
        world.snapshot(name, false).unwrap();
    }
    // Where each row is in memory, and how many rows hold a body that was forgotten.
    let rows = |world: &World| -> (Vec<usize>, usize) {
        let Some(Value::List(notes)) = world.read("notes") else { panic!("the notes") };
        let each = notes.rows().map(|(_, row)| (std::ptr::from_ref(row) as usize, row.field("body").cloned()));
        let (places, bodies): (Vec<usize>, Vec<Option<Value>>) = each.unzip();
        (places, bodies.iter().filter(|body| **body == Some(Value::Forgotten)).count())
    };
    let (places, forgotten) = rows(&world);
    assert_eq!((places.len(), forgotten), (200, 0));
    assert!(world.call("leave", "anna", Vec::new(), None).ok());
    assert_eq!(rows(&world), (places.clone(), 2));
    for name in people {
        world.snapshot(name, false).unwrap();
    }
    assert!(world.call("leave", "bruno", Vec::new(), None).ok());
    assert_eq!(rows(&world), (places, 100));
}

// A person's name that reaches the team of their clinic sorts and filters the rows of a window whose view is the team's
// alone, and is counted there: the window reads each name it is told of, and one of another clinic is told of no other.
#[test]
fn a_flow_sorts_and_searches_by_a_name_that_reaches_each_window_its_rows_do() {
    let app = "purpose care \"Caring for the patients of a clinic\"
record Clinic { id: Id }
record Staff { id: Id, clinic: Id, person: Id }
record Patient { id: Id, clinic: Id, personal name of id: Text for care, visits: Int }
shared clinics: List[Clinic] = []
shared staff: List[Staff] = []
shared patients: List[Patient] = []
relation team of Clinic in staff by clinic
export pure has(name: Text, q: Text) -> Bool { name.contains(q) }
view Row(Patient) for care {
  allow caller in clinic.team
  id
  name to clinic.team
  visits to clinic.team
}
export flow by_name(patients, q: Text) as Row limit 3 where has(name, q) sort name
effect open() -> Id {
  allow anyone
  let id = Id.new()
  clinics[id] <- Clinic { id: id }
  let tie = Id.new()
  staff[tie] <- Staff { id: tie, clinic: id, person: caller }
  id
}
effect join(clinic: Id, personal name of caller: Text) for care {
  allow anyone
  patients[caller] <- Patient { id: caller, clinic: clinic, name: name, visits: 2 }
}
";
    let home = "<skelpy setup screen home>
  import app { by_name, has }
</skelpy>
<template>
  <main>
    <p s-for=\"p in by_name('') key p.id\">{p.name}</p>
    <p s-for=\"p in by_name('7') key p.id\">{p.name}</p>
    <b>{by_name('').count(|p| has(p.name, \"1\") and p.name != \"p001\")}</b>
    <i>{by_name('7').sum(|p| if p.visits is some(visits) { visits } else { 100 })}</i>
  </main>
</template>
";
    let mut world = World::new(compiled("clinic", app, home), Ids::Seeded(5));
    world.logs.echo = false;
    let clinics = ["ada", "bo"].map(|doctor| {
        world.session(doctor, None);
        let Outcome::Done(id) = world.call("open", doctor, vec![], None) else { panic!("the clinic opens") };
        id
    });
    // Enough of them for the collection to be read by its indexes, and the names of one clinic among the other's.
    for n in (0..180).rev() {
        let who = format!("patient {n}");
        world.session(&who, None);
        let name = Value::text(format!("p{n:03}"));
        assert!(world.call("join", &who, vec![clinics[n % 2].clone(), name], None).ok());
    }
    world.session("cy", None);
    let seen = ["ada", "bo", "cy"].map(|who| {
        let sent = world.snapshot(who, true).unwrap();
        let env = sent.field("env").unwrap();
        let names = |flow: &str| -> Vec<Value> {
            env.field(flow).unwrap().items().iter().map(|row| row.field("name").unwrap().reveal().clone()).collect()
        };
        let totals = ["by_name#Page.1", "by_name#Page.2"].map(|total| env.field(total).cloned());
        (names("by_name"), names("by_name@2"), totals)
    });
    let shown = |names: &[&str]| -> Vec<Value> { names.iter().map(|name| Value::text(*name)).collect() };
    let both = |count: i64, visits: i64| [count, visits].map(|total| Some(Value::Int(total)));
    assert_eq!(
        seen,
        [
            (shown(&["p000", "p002", "p004"]), shown(&["p070", "p072", "p074"]), both(45, 20)),
            (shown(&["p001", "p003", "p005"]), shown(&["p007", "p017", "p027"]), both(53, 52)),
            (shown(&[]), shown(&[]), both(0, 0)),
        ]
    );
}

// `back` closed the first dialog of a screen alone, and with a second one open it left the screen.
#[test]
fn back_closes_the_last_dialog_that_is_open_before_it_leaves() {
    let home = "<skelpy setup screen home>
  local editing = false
  local asking = false
  local lines = true
</skelpy>
<template>
  <main>
    <p s-if=\"lines\">a line</p>
    <dialog s-if=\"editing\" aria-label=\"Edit\"><p>edit</p>
      <dialog s-if=\"asking\" aria-label=\"Sure\"><p>sure</p></dialog></dialog>
  </main>
</template>
";
    let room = "<skelpy setup screen>\n</skelpy>\n<template>\n  <main>room</main>\n</template>\n";
    let mut world =
        World::new(compiled_views("layers", "shared n = 0\n", &[("Home", home), ("Room", room)]), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    let told = world.snapshot("w", true).unwrap().field("tells").unwrap().items().to_vec();
    assert_eq!(told, [Value::text("editing"), Value::text("asking")]);
    assert!(world.go("w", "Room", Vec::new(), true, None).unwrap());
    assert!(world.go("w", "Home", Vec::new(), true, None).unwrap());
    for name in ["editing", "asking"] {
        world.set_local("w", name, Value::Bool(true));
    }
    let closed = |world: &mut World| -> Vec<(String, Value)> {
        assert!(world.back("w").unwrap());
        assert_eq!(world.screen_name("w"), "Home");
        let patch = world.own_patch("w").unwrap();
        let Some(Value::Rec(changed)) = patch.field("changed") else { panic!("a patch") };
        changed.iter().map(|(name, value)| (name.to_string(), value.clone())).collect()
    };
    world.snapshot("w", true).unwrap();
    assert_eq!(closed(&mut world), [("asking".to_string(), Value::Bool(false))]);
    assert_eq!(closed(&mut world), [("editing".to_string(), Value::Bool(false))]);
    assert!(world.back("w").unwrap());
    assert_eq!(world.screen_name("w"), "Room");
}

// An argument is read from what the window is sent, so of another person's field it is sealed and finds no row, and the
// name its rows come under says nothing of the field.
#[test]
fn a_flow_drawn_with_another_persons_value_finds_nothing_and_says_nothing_of_it() {
    let app = "export record Person { id: Id, name: Text, personal phone of id: Text }
record Call { id: Id, number: Text }
shared people: List[Person] = []
shared calls: List[Call] = []
export view Card(Person) { allow anyone id name phone }
export view CallRow(Call) { allow anyone id number }
export flow all(people) as Card limit 20
export flow calls_of(calls, asked: Text) as CallRow limit 20 where number == asked
export effect join(name: Text, phone: Text) {
  allow anyone
  people[caller] <- Person { id: caller, name: name, phone: phone }
}
export effect note(number: Text) {
  allow anyone
  let id = Id.new()
  calls[id] <- Call { id: id, number: number }
}
";
    let body = "    <div s-for=\"p in app.all key p.id\">{p.name} {p.phone}\n      <i s-for=\"c in app.calls_of(p.phone) key c.id\">called</i></div>\n";
    let mut world = World::new(compiled("asked", app, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    let text = |word: &str| Value::text(word);
    assert!(world.call("join", "anna", vec![text("Anna"), text("333-4455")], None).ok());
    assert!(world.call("note", "anna", vec![text("333-4455")], None).ok());
    let mut rows = |who: &str| -> (usize, String) {
        let sent = world.snapshot(who, true).unwrap();
        let env = sent.field("env").unwrap();
        let Value::Rec(names) = env else { panic!("values") };
        let of = names.iter().filter(|(name, _)| name.starts_with("calls_of"));
        (of.map(|(_, rows)| rows.items().len()).sum(), format!("{sent:?}"))
    };
    assert_eq!(rows("anna").0, 1);
    let (found, sent) = rows("bruno");
    assert_eq!(found, 0);
    assert!(!sent.contains("333-4455"), "{sent}");
}

// A window learns nothing of what others do where it does not see it, nor that they did anything: not from what it is
// sent, nor from being sent something. Under `skelpy dev` it is told of each commit, and what it cost.
#[test]
fn a_change_a_window_is_not_shown_sends_it_nothing() {
    let alone = |body: &str| page(body).replace("  presence typing = false\n", "");
    let mine = alone("    <p s-for=\"r in app.mine key r.id\">{r.title}</p>\n");
    let prog = compiled("news", SLOTS, &mine);
    let world = |causes: bool| {
        let mut world = World::new(prog.clone(), Ids::Seeded(5));
        world.logs.echo = false;
        world.dev.causes = causes;
        for name in ["w", "x"] {
            world.session(name, None);
            world.snapshot(name, true).unwrap();
        }
        world
    };
    let put = |world: &mut World, name: &str| {
        assert!(world.call("put", name, vec![Value::text(name), Value::text("mon")], None).ok());
        world.fanout(|world| ["w", "x"].map(|name| world.news(name).unwrap()))
    };
    let mut built = world(false);
    for seq in 1..=2 {
        let [w, x] = put(&mut built, "x");
        assert_eq!(w, None);
        let x = x.unwrap();
        assert!(x.field("changed").unwrap().field("mine").is_some());
        assert_eq!(x.field("seq"), Some(&Value::Int(seq)));
        for of_the_commit in ["bytes", "slow", "fields", "flows", "effects", "cause"] {
            assert_eq!(x.field(of_the_commit), None, "{of_the_commit}");
        }
    }
    // It is up to every commit all the same, and says so when it is told something.
    assert!(!built.has_untold("w"));
    let [w, x] = put(&mut built, "w");
    assert_eq!((w.unwrap().field("seq"), x), (Some(&Value::Int(3)), None));
    // A window that was hidden meanwhile is sent nothing when it is shown again.
    built.suspend("w");
    assert!(built.call("put", "x", vec![Value::text("x"), Value::text("mon")], None).ok());
    assert!(built.has_untold("w"));
    assert_eq!(built.resume("w").unwrap(), None);
    // A value the window set is told to be taken, whatever changed beside it.
    built.set_local("w", "q", Value::text("typed"));
    built.taken("w", 7, &[], true);
    let [w, _] = put(&mut built, "x");
    assert_eq!(w.unwrap().field("set"), Some(&Value::Int(7)));

    let mut dev = world(true);
    let [w, _] = put(&mut dev, "x");
    let w = w.unwrap();
    assert_eq!(w.field("effects"), Some(&Value::List([Value::text("put")].into_iter().collect())));
    assert!(changed(&w, "mine").is_none() && w.field("cause").is_some());
}

#[test]
fn a_window_shown_again_is_sent_nothing_when_nothing_changed_and_what_was_set_meanwhile() {
    let body = "    <p s-for=\"r in app.all key r.id\">{r.title}</p>\n";
    // A screen of a presence is told who is there again, as it was itself away.
    let alone = page(body).replace("  presence typing = false\n", "");
    let mut world = World::new(compiled("shown", SLOTS, &alone), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    puts(&mut world, &[("a", "mon")]);
    world.snapshot("w", true).unwrap();
    world.suspend("w");
    assert_eq!(world.resume("w").unwrap(), None);
    // An effect that sets a value of the window and commits nothing is told to the window alone.
    assert!(world.call("name_it", "w", vec![Value::text("typed")], None).ok());
    assert!(world.has_own("w"));
    let patch = world.snapshot("w", false).unwrap();
    assert_eq!(patch.field("changed").unwrap().field("q"), Some(&Value::text("typed")));
    assert!(!world.has_own("w"));
}

#[test]
fn a_window_knows_what_it_holds_of_a_presence_another_window_holds_true() {
    let body = "    <p s-if=\"typing\">typing, {presence.count} of {app.all.count()}</p>\n";
    let mut world = World::new(compiled("presence", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    for name in ["w", "x"] {
        world.session(name, None);
    }
    world.set_local("x", "typing", Value::Bool(true));
    let sent = world.snapshot("w", true).unwrap();
    assert_eq!(sent.field("env").unwrap().field("typing"), Some(&Value::Bool(true)));
    assert_eq!(sent.field("own").unwrap().field("typing"), Some(&Value::Bool(false)));
    // Only what the screen reads of `presence` is sent.
    let presence = sent.field("env").unwrap().field("presence").unwrap();
    assert_eq!((presence.field("count"), presence.field("typing")), (Some(&Value::Int(2)), None));
    let theirs = world.snapshot("x", true).unwrap();
    assert!(theirs.field("own").is_none());
    assert_eq!(theirs.field("keeps").map(|names| names.items().len()), Some(2));
}

#[test]
fn a_flow_is_drawn_for_each_item_of_a_list_the_view_writes_and_for_what_a_condition_finds() {
    use skelpy_core::wire::rows_name;
    let body = "    <ul><li s-for=\"d in ['mon', 'tue']\"><b s-for=\"r in app.by_day(d) key r.id\">{r.title}</b></li></ul>\n    <p s-if=\"app.all.first() is some(f)\"><i s-for=\"r in app.by_day(f.on) key r.id\">{r.title}</i></p>\n";
    let mut world = World::new(compiled("days", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    puts(&mut world, &[("a", "mon"), ("b", "tue"), ("c", "wed")]);
    let sent = world.snapshot("w", true).unwrap();
    let env = sent.field("env").unwrap();
    assert_eq!(titles(env, &rows_name("by_day", &[Value::text("tue")])), Some(vec!["b".into()]));
    assert_eq!(titles(env, &rows_name("by_day", &[Value::text("wed")])), None);
    assert_eq!(titles(env, &rows_name("by_day@2", &[Value::text("mon")])), Some(vec!["a".into()]));
}

const COMPANIES: &str = "record Company {
  id: Id
  name: Text
}
record Member {
  id: Id
  person: Id
}
export shared companies: List[Company] = []
export shared members: List[Member] = []
tenant Company members Member
export effect found(name: Text) -> Id outside tenant {
  allow anyone
  let company = Id.new()
  companies[company] <- Company { id: company, name: name }
  let member = Id.new()
  members[member] <- Member { id: member, person: caller, company: company }
  company
}
export shared notes = 0
";

#[test]
fn a_window_sees_who_is_on_its_screen_in_its_own_organisation_alone() {
    let home =
        "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <main>home</main>\n</template>\n";
    let screen = "<skelpy setup screen>\n  import app { notes }\n  presence typing = false\n  presence at = 0 across\n</skelpy>\n\n<template>\n  <main>{presence.count} {typing} {presence.at.length()} {notes}</main>\n</template>\n";
    let mut world =
        World::new(compiled_views("companies", COMPANIES, &[("Home", home), ("Page", screen)]), Ids::Seeded(5));
    world.logs.echo = false;
    for name in ["anna", "bruno"] {
        world.session(name, None);
        let company = match world.call("found", name, vec![Value::text(name)], None) {
            Outcome::Done(company) => company,
            other => panic!("{other:?}"),
        };
        assert!(world.go(name, "Page", Vec::new(), true, Some(company)).unwrap());
    }
    world.set_local("bruno", "typing", Value::Bool(true));
    let sent = world.snapshot("anna", true).unwrap();
    let env = sent.field("env").unwrap();
    assert_eq!(env.field("typing"), Some(&Value::Bool(false)));
    let presence = env.field("presence").unwrap();
    assert_eq!(presence.field("count"), Some(&Value::Int(1)));
    assert_eq!(presence.field("at").map(|at| at.items().len()), Some(0));
}

// A call inside an organisation is nothing to the windows of the others, which are sent no frame and stay right after;
// and a row it writes again stays where it is among the organisation's.
#[test]
fn a_window_is_told_nothing_of_what_a_call_wrote_in_another_organisation() {
    let app = format!(
        "{COMPANIES}record Line {{
  id: Id
  text: Text
  n: Int
}}
view Shown(Line) {{
  allow anyone
  id
  text
  n
}}
export shared lines: List[Line] = []
export flow all(lines) as Shown limit 100
export effect write(text: Text, n: Int) -> Id {{
  allow anyone
  let id = Id.new()
  lines[id] <- Line {{ id: id, text: text, n: n }}
  id
}}
export effect again(id: Id, n: Int) {{
  allow anyone
  lines[id].n <- n
}}
"
    );
    let home =
        "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <main>home</main>\n</template>\n";
    let screen = "<skelpy setup screen>\n  import app\n</skelpy>\n\n<template>\n  <main><p s-for=\"l in app.all key l.id\">{l.text} {l.n}</p>{app.all.sum(|l| l.n)}</main>\n</template>\n";
    let mut world = World::new(compiled_views("apart", &app, &[("Home", home), ("Page", screen)]), Ids::Seeded(5));
    world.logs.echo = false;
    let mut firsts: Vec<Value> = Vec::new();
    let done = |outcome: Outcome| match outcome {
        Outcome::Done(value) => value,
        other => panic!("{other:?}"),
    };
    for name in ["anna", "bruno"] {
        world.session(name, None);
        let company = done(world.call("found", name, vec![Value::text(name)], None));
        assert!(world.go(name, "Page", Vec::new(), true, Some(company)).unwrap());
        for n in 1..=80 {
            let id = done(world.call("write", name, vec![Value::text(format!("{name} {n}")), Value::Int(1)], None));
            if n == 1 {
                firsts.push(id);
            }
        }
        world.snapshot(name, true).unwrap();
    }
    let news = |world: &mut World, name: &str| world.fanout(|world| world.news(name)).unwrap();
    news(&mut world, "anna");
    // Anna's company writes: Bruno's window is sent nothing, and Anna's the row where it was and the total.
    done(world.call("again", "anna", vec![firsts[0].clone(), Value::Int(5)], None));
    assert_eq!(news(&mut world, "bruno"), None);
    let sent = news(&mut world, "anna").expect("a patch");
    assert_eq!(sent.field("changed").and_then(|changed| changed.field("all#Page.1")), Some(&Value::Int(84)));
    let held = |world: &mut World, name: &str| {
        let whole = world.snapshot(name, true).unwrap();
        let env = whole.field("env").expect("the names of a window");
        let first = env.field("all").and_then(|rows| rows.items().first().cloned()).expect("a row");
        (field_text(&first, "text"), field_int(&first, "n"), env.field("all#Page.1").cloned())
    };
    assert_eq!(held(&mut world, "anna"), ("anna 1".to_string(), 5, Some(Value::Int(84))));
    // Bruno's own is sent after, as if the other had not been.
    done(world.call("again", "bruno", vec![firsts[1].clone(), Value::Int(3)], None));
    assert_eq!(news(&mut world, "anna"), None);
    let sent = news(&mut world, "bruno").expect("a patch");
    assert_eq!(sent.field("changed").and_then(|changed| changed.field("all#Page.1")), Some(&Value::Int(82)));
    assert_eq!(held(&mut world, "bruno"), ("bruno 1".to_string(), 3, Some(Value::Int(82))));
}

#[test]
fn a_window_is_sent_the_totals_its_screen_reads_and_each_again_when_it_changes() {
    let body = "    <p>{app.all.count()} and {app.mine.count(|r| r.on == q)}</p>\n";
    let mut world = World::new(compiled("totals", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    let whole = world.snapshot("w", true).unwrap();
    let env = whole.field("env").unwrap();
    assert_eq!((env.field("all#Page.1"), env.field("mine#Page.2")), (Some(&Value::Int(0)), Some(&Value::Int(0))));
    // Over every row the window may see, and not the five it is sent; and the total that stays as it was is not sent.
    puts(&mut world, &[("a", "mon"), ("b", "mon"), ("c", "mon"), ("d", "mon"), ("e", "mon"), ("f", "tue")]);
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert_eq!(changed.field("all#Page.1"), Some(&Value::Int(6)));
    assert_eq!(changed.field("mine#Page.2"), None);
    // A value of the window a total reads changes that total alone.
    world.set_local("w", "q", Value::text("mon"));
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert_eq!((changed.field("all#Page.1"), changed.field("mine#Page.2")), (None, Some(&Value::Int(5))));
}

// A total of the rows a flow gives for its arguments counts every one of them, and not only those the window is sent, and
// what is read inside the rows of another flow is sent for each.
#[test]
fn a_window_is_sent_the_total_of_a_flow_by_its_arguments() {
    let app = SLOTS.replace("as Row limit 50 where on == day", "as Row limit 2 where on == day");
    let body = "    <p>{app.by_day(q).count()} of {app.all.count()}</p>
    <p s-for=\"r in app.all key r.id\">{app.by_day(r.on).length()}</p>\n";
    let mut world = World::new(compiled("total_by", &app, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    let whole = world.snapshot("w", true).unwrap();
    let env = whole.field("env").unwrap();
    assert_eq!((env.field("by_day#Page.1"), env.field("all#Page.2")), (Some(&Value::Int(0)), Some(&Value::Int(0))));
    puts(&mut world, &[("a", "mon"), ("b", "mon"), ("c", "mon"), ("d", "tue")]);
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert_eq!((changed.field("by_day#Page.1"), changed.field("all#Page.2")), (None, Some(&Value::Int(4))));
    // The rows of each day that a row drawn names, whatever the window chose.
    let sent: Vec<usize> = match changed {
        Value::Rec(rec) => {
            let named = rec.iter().filter(|(name, _)| name.starts_with("by_day") && !name.contains('.'));
            named.map(|(_, rows)| rows.items().len()).collect()
        }
        _ => Vec::new(),
    };
    assert_eq!(sent, [2, 1], "{changed:?}");
    world.set_local("w", "q", Value::text("mon"));
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert_eq!((changed.field("by_day#Page.1"), changed.field("all#Page.2")), (Some(&Value::Int(3)), None));
}

// A condition, an argument, and a total read the state through a pure as much as by its name.
#[test]
fn a_window_is_sent_again_what_a_pure_reads_the_state_for() {
    let more = "export shared weekday: Text = \"mon\"
shared heading: Text = \"a\"
pure picked(text: Text) -> Bool { text == heading }
export pure today() -> Text { weekday }
export pure is_long(id: Id) -> Bool { slots[id] is some(slot) and slot.title.length() > 1 }
export flow chosen(slots) as Row limit 5 where picked(title)
export effect choose(text: Text, on: Text) {
  allow anyone
  heading <- text
  weekday <- on
}
export effect call_it(id: Id, text: Text) {
  allow anyone
  slots[id].title <- text
}
";
    let app = format!("{SLOTS}{more}");
    let body = "    <p s-for=\"r in app.chosen key r.id\">{r.title}</p>\n    <p s-for=\"r in app.by_day(app.today()) key r.id\">{r.title}</p>\n    <p>{app.all.count(|r| app.is_long(r.id))}</p>\n";
    let mut world = World::new(compiled("by_pures", &app, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    puts(&mut world, &[("a", "mon"), ("b", "tue")]);
    world.session("w", None);
    let whole = world.snapshot("w", true).unwrap();
    let env = whole.field("env").unwrap();
    assert_eq!((titles(env, "chosen"), titles(env, "by_day")), (Some(vec!["a".into()]), Some(vec!["a".into()])));
    assert_eq!(env.field("all#Page.1"), Some(&Value::Int(0)));
    let id = world.read("slots").unwrap().items().iter().next().unwrap().field("id").unwrap().clone();
    for (effect, args) in
        [("choose", vec![Value::text("b"), Value::text("tue")]), ("call_it", vec![id, Value::text("aa")])]
    {
        assert!(world.call(effect, "w", args, None).ok(), "{effect}");
        let patch = world.snapshot("w", false).unwrap();
        world.session("now", None);
        let whole = world.snapshot("now", true).unwrap();
        let (changed, env) = (patch.field("changed").unwrap(), whole.field("env").unwrap());
        for name in ["chosen", "by_day", "all#Page.1"] {
            let was = if effect == "choose" { name != "all#Page.1" } else { name == "all#Page.1" };
            assert_eq!(changed.field(name).is_some(), was, "{name} after {effect}: {changed:?}");
        }
        if effect == "choose" {
            assert_eq!(
                (titles(env, "chosen"), titles(env, "by_day")),
                (Some(vec!["b".into()]), Some(vec!["b".into()]))
            );
        } else {
            assert_eq!(changed.field("all#Page.1"), Some(&Value::Int(1)));
        }
    }
}

#[test]
fn a_window_that_moves_rows_its_screen_does_not_draw_is_told_of_no_effect() {
    let body = "    <p s-for=\"r in app.all key r.id\">{r.title}</p>\n";
    let mut world = World::new(compiled("undrawn", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.dev.causes = true;
    world.session("w", None);
    world.snapshot("w", true).unwrap();
    puts(&mut world, &[("a", "mon")]);
    let patch = world.snapshot("w", false).unwrap();
    assert_eq!(patch.field("effects").unwrap().items().len(), 1);
    for flow in ["mine", "all"] {
        world.set_scroll("w", flow, 0).unwrap();
        let patch = world.snapshot("w", false).unwrap();
        assert!(patch.field("effects").unwrap().items().is_empty() && patch.field("cause").is_none(), "{flow}");
    }
}

#[test]
fn a_hidden_window_is_sent_what_it_missed_whoever_changed_it_and_whatever_it_was_told_meanwhile() {
    let body = "    <p s-for=\"r in app.all key r.id\">{r.title}</p>\n";
    let mut world = World::new(compiled("hidden", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    for name in ["w", "x"] {
        world.session(name, None);
        world.snapshot(name, true).unwrap();
    }
    puts(&mut world, &[("a", "mon")]);
    world.snapshot("w", false).unwrap();
    // What the window holds of the rows after a patch, which says them whole, as a delta of what it held, or not at all.
    let take = |held: &mut Value, patch: &Value| {
        if let Some(sent) = patch.field("env").or(patch.field("changed")).and_then(|said| said.field("all")) {
            *held = if is_delta(sent) { apply_delta(held, sent).unwrap() } else { sent.clone() };
        }
    };
    let titles = |held: &Value| held.items().iter().map(|row| field_text(row, "title")).collect::<String>();
    let mut held = Value::None;
    take(&mut held, &world.snapshot("w", true).unwrap());
    // A row it added itself, by a call that was on its way when it was hidden.
    world.suspend("w");
    puts(&mut world, &[("b", "mon")]);
    take(&mut held, &world.resume("w").unwrap().expect("a row came"));
    assert_eq!(titles(&held), "ab");
    // Rows of another window, and meanwhile patches of its own, each of which says the last change alone.
    world.suspend("w");
    assert!(world.call("put", "x", vec![Value::text("c"), Value::text("mon")], None).ok());
    // Of no row: a change of what the window does not read.
    assert!(world.call("ring", "x", Vec::new(), None).ok());
    assert!(world.call("name_it", "w", vec![Value::text("typed")], None).ok());
    take(&mut held, &world.snapshot("w", false).unwrap());
    world.set_scroll("w", "mine", 0).unwrap();
    take(&mut held, &world.snapshot("w", false).unwrap());
    if let Some(patch) = world.resume("w").unwrap() {
        take(&mut held, &patch);
    }
    assert_eq!(titles(&held), "abc");
}

const TABLE: &str = "export shared prices: Map[Int, Int] = [:]
export shared open: Set[Int] = Set.of([])
effect fill(from: Int) {
  allow anyone
  prices <- [0, 1, 2, 3, 4, 5, 6, 7, 8, 9].fold(prices, |tens, a|
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9].fold(tens, |held, b| held.with(from + a * 10 + b, a))
  )
}
effect price(product: Int, cents: Int) {
  allow anyone
  prices[product] <- cents
  open <- open.with(product)
}
effect take_out(product: Int) {
  allow anyone
  drop prices[product]
  drop open[product]
}
";

// A map and a set are written, sent, and kept by the entries that change, however many they hold: a table whose bytes are
// many times what one commit writes at most is written on, a window is sent the entry, and a log gives the table back.
#[test]
fn a_table_is_written_sent_and_kept_by_its_entries() {
    let body = "    <p s-for=\"p in app.prices.entries()\">{p.1}</p>\n    <b>{app.open.length()}</b>\n";
    let page = format!(
        "<skelpy setup screen home>\n  import app\n</skelpy>\n\n<template>\n  <main>\n{body}\n  </main>\n</template>\n"
    );
    let prog = compiled("table", TABLE, &page);
    let dir = std::env::temp_dir().join(format!("skelpy-windows-table-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut world = World::open(&prog, &dir.join("app.log"), Ids::Seeded(5)).unwrap();
    world.logs.echo = false;
    let mut held: [Value; 2] = [Value::None, Value::None];
    let names = ["prices", "open"];
    let windows = ["w", "x", "y"];
    let take = |held: &mut [Value; 2], patch: &Value| {
        let said = patch.field("env").or(patch.field("changed"));
        for (held, name) in held.iter_mut().zip(names) {
            if let Some(sent) = said.and_then(|said| said.field(name)) {
                *held = if is_delta(sent) { apply_delta(held, sent).unwrap() } else { sent.clone() };
            }
        }
    };
    world.session("w", None);
    for from in 0..100 {
        assert!(world.call("fill", "w", vec![Value::Int(from * 100)], None).ok());
    }
    for name in windows {
        world.session(name, None);
        take(&mut held, &world.snapshot(name, true).unwrap());
    }
    let is = |world: &World| names.map(|name| world.read(name).cloned().unwrap());
    assert!(held == is(&world) && bytes(&held[0]) > 150_000);
    world.suspend("y");
    let mut asleep = held.clone();
    // One entry changed, one made, and one taken away, each sent to every window as itself.
    for (effect, args) in [
        ("price", vec![7, 5]),
        ("price", vec![70_000, 6]),
        ("take_out", vec![7]),
        ("price", vec![7, 5]),
        ("price", vec![7, 5]),
    ] {
        assert!(world.call(effect, "w", args.into_iter().map(Value::Int).collect(), None).ok());
        let sent = world.fanout(|world| ["w", "x"].map(|name| world.snapshot(name, false).unwrap()));
        assert!(bytes(&sent[1]) < 600, "{} bytes", bytes(&sent[1]));
        take(&mut held, &sent[1]);
        assert!(held == is(&world), "after {effect}");
        let event = world.log().last().unwrap();
        assert!(bytes(&event.writes) < 300, "{}", event.writes.show());
    }
    // The last wrote what was there, which is no change, and no event.
    assert_eq!(world.log().len(), 104);
    let missed = world.resume("y").unwrap().expect("it missed some");
    take(&mut asleep, &missed);
    assert!(bytes(&missed) < 800 && asleep == held, "{}", missed.show());
    let now = is(&world);
    drop(world);
    let again = World::open(&prog, &dir.join("app.log"), Ids::Seeded(5)).unwrap();
    assert!(is(&again) == now, "the log gives back the tables");
    let _ = std::fs::remove_dir_all(&dir);
}

// A window that connected again in the middle of a turn held the rows of its first commit, and the patch worked out for
// it, which lacked them, went to every other window of the screen.
#[test]
fn a_patch_worked_out_for_a_window_that_holds_more_is_not_another_s() {
    let body = "    <p s-for=\"r in app.all key r.id\">{r.title}</p>\n";
    let mut world = World::new(compiled("shared", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    puts(&mut world, &[("a", "mon")]);
    let mut held = [Value::None, Value::None];
    for (name, held) in ["w", "x"].iter().zip(&mut held) {
        world.session(name, None);
        *held = world.snapshot(name, true).unwrap().field("env").unwrap().field("all").unwrap().clone();
    }
    // A turn of a built server: a commit, the window back from where it was, another commit, and one patch for both.
    let began = world.seq();
    puts(&mut world, &[("b", "mon")]);
    held[0] = world.reconnect("w", began).unwrap().field("changed").unwrap().field("all").unwrap().clone();
    puts(&mut world, &[("c", "mon")]);
    world.changed_since(began);
    let sent = world.fanout(|world| ["w", "x"].map(|name| world.snapshot(name, false).unwrap()));
    for (held, sent) in held.iter().zip(&sent) {
        let after = apply_delta(held, sent.field("changed").unwrap().field("all").unwrap()).unwrap();
        assert_eq!(after.items().iter().map(|row| field_text(row, "title")).collect::<String>(), "abc");
    }
}

const SHOP: &str = "record Order {
  id: Id
  owner: Id
  title: Text
  personal phone of owner: Text
  n: Int
}
record Line {
  id: Id
  order: Id
  text: Text
}
shared orders: List[Order] = []
shared lines: List[Line] = []
export shared stock: Map[Text, Int] = [:]
export shared tags: Set[Text] = Set.of([])
export shared left = 5
view OrderRow(Order) {
  allow anyone
  id
  title
  n
}
view OwnRow(Order) {
  allow caller == owner
  id
  title
  phone
}
view LineRow(Line) {
  allow anyone
  id
  order
  text
}
export flow all(orders) as OrderRow limit 6 sort title
export flow last(orders) as OrderRow limit 3 from end
export flow mine(orders) as OwnRow limit 4 sort title desc
export flow found(orders, t: Text) as OrderRow limit 5 where title == t sort n
export flow lines_of(lines, o: Id) as LineRow limit 3 where order == o
export effect add(title: Text) {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, owner: caller, title: title, phone: title, n: 0 }
}
export effect bump(id: Id) {
  allow anyone
  if orders[id] is some(o) { orders[id].n <- o.n + 1 }
}
export effect take_out(id: Id) {
  allow anyone
  drop orders[id]
}
export effect write(order: Id, text: Text) {
  allow anyone
  let id = Id.new()
  lines[id] <- Line { id: id, order: order, text: text }
}
export effect put(k: Text, v: Int) {
  allow anyone
  stock[k] <- v
}
export effect del(k: Text) {
  allow anyone
  drop stock[k]
}
export effect tag(t: Text) {
  allow anyone
  tags <- tags.with(t)
}
export effect untag(t: Text) {
  allow anyone
  drop tags[t]
}
export effect buy(said: Text) {
  allow anyone
  left <- left - 1
  q = said
  note = said
}
export effect jump(word: Bool) {
  allow anyone
  if word { tell scroll \"bottom\" } else { tell scroll \"top\" }
}
export effect forget_me() {
  allow anyone
  forget caller
}
";

const SHOP_HOME: &str = "<skelpy setup screen home>
  import app
  local was = app.left
  local note = \"\"
  presence typing = false
  presence word = \"\"
</skelpy>

<template>
  <main>
  <p>{app.left} {was} {note} {typing} {presence.count} {presence.word.length()} {app.all.count()}</p>
  <p s-for=\"p in app.stock.entries()\">{p.0} {p.1}</p>
  <p s-for=\"t in app.tags.list()\">{t}</p>
  <div s-scroll=\"app.all\"><p s-for=\"o in app.all key o.id\">{o.title} {o.n}
    <i s-for=\"l in app.lines_of(o.id) key l.id\">{l.text}</i></p></div>
  <div s-scroll=\"app.last\"><p s-for=\"o in app.last key o.id\">{o.title}</p></div>
  </main>
</template>
";

const SHOP_SHELF: &str = "<skelpy setup screen>
  import app
  params(t: Text)
  local q = \"a\"
  local note = \"\"
</skelpy>

<template>
  <main>
  <p>{app.left} {t} {note}</p>
  <p s-for=\"p in app.stock.entries()\">{p.0} {p.1}</p>
  <div s-scroll=\"app.all\"><p s-for=\"o in app.all key o.id\">{o.title}</p></div>
  <label>Q <input s-model=\"q\" /></label>
  <p s-for=\"o in app.mine key o.id\">{o.title} {o.phone}</p>
  <p s-for=\"o in app.found(q) key o.id\">{o.title}</p>
  <p s-for=\"o in app.found(t) key o.id\">{o.title}</p>
  </main>
</template>
";

// A window's socket: none, one opened on which it said nothing yet, or one on which it said where it is.
#[derive(Clone, Copy, PartialEq)]
enum Socket {
    Closed,
    Open,
    Greeted,
}

// A window's browser and its connection: the session a browser runs, the name of the window of each connection, what of
// the frames it is sent was not delivered yet, and whether the server is let write to it.
struct Browser {
    session: Session,
    device: &'static str,
    /// The address it shows.
    path: String,
    name: String,
    frames: Vec<Vec<u8>>,
    socket: Socket,
    missed: bool,
    behind: bool,
    hidden: bool,
    /// What its `note` is to be, a value the server does not read and is not told: the last the person or the program
    /// set, since it came to where it is.
    note: Value,
}

impl Browser {
    // Whether it shows the place the server has it at, or is about to, so what it sets is of that place.
    fn stays_at(&self, place: &str) -> bool {
        let mut sent = self.frames.iter().map(|frame| codec::decode(frame).unwrap().field("path").cloned());
        self.path == place && sent.all(|path| path.is_none_or(|path| path == Value::text(place)))
    }
}

// A server of windows as a built one is, or one of `skelpy dev`, `causes`: what the windows send in a turn is run one
// after another, the commits of the turn go to them as one patch at its end, or each at once, and nothing goes out
// before.
struct Shop {
    world: World,
    browsers: Vec<Browser>,
    connections: usize,
    causes: bool,
    turn_from: i64,
}

impl Shop {
    fn new(prog: &Arc<Program>, causes: bool) -> Shop {
        let mut world = World::new(prog.clone(), Ids::Seeded(5));
        world.logs.echo = false;
        world.dev.causes = causes;
        Shop { world, browsers: Vec::new(), connections: 0, causes, turn_from: 0 }
    }

    // A socket opened: a window bound to its person, which says nothing yet.
    fn connect(&mut self, at: usize) {
        self.connections += 1;
        let browser = &mut self.browsers[at];
        browser.name = format!("window-{}", self.connections);
        (browser.socket, browser.missed, browser.behind) = (Socket::Open, false, false);
        self.world.bind(&browser.name, browser.device);
    }

    // The socket cut: what was on its way is lost.
    fn cut(&mut self, at: usize) {
        let browser = &mut self.browsers[at];
        browser.socket = Socket::Closed;
        browser.frames.clear();
        browser.session.take_sent();
        browser.session.closed();
        browser.note = browser.session.env.get("note").cloned().unwrap_or(Value::text(""));
        let screen = self.world.screen_name(&browser.name);
        self.world.close(&browser.name);
        self.world.presence_moved(&[screen.as_str().into()]);
    }

    fn send(&mut self, at: usize, frame: &Value) {
        self.browsers[at].frames.push(codec::encode(frame).unwrap());
    }

    fn broadcast(&mut self) {
        let Shop { world, browsers, .. } = self;
        world.fanout(|world| {
            for browser in browsers.iter_mut().filter(|browser| browser.socket != Socket::Closed) {
                if !world.is_awake(&browser.name) || !world.has_untold(&browser.name) {
                    continue;
                }
                if browser.behind || browser.missed {
                    browser.missed = true;
                    continue;
                }
                if let Some(patch) = world.news(&browser.name).unwrap() {
                    browser.frames.push(codec::encode(&patch).unwrap());
                }
            }
        });
    }

    fn committed(&mut self, before: i64) {
        if self.causes && self.world.seq() != before {
            self.broadcast();
        }
    }

    // What a window sent, run as the server runs it.
    fn receive(&mut self, at: usize) {
        for bytes in self.browsers[at].session.take_sent() {
            let msg = codec::decode(&bytes).unwrap();
            let name = self.browsers[at].name.clone();
            let kind = field_text(&msg, "k");
            if self.browsers[at].socket != Socket::Greeted && kind != "hello" {
                continue;
            }
            if let Some(Value::Int(set)) = msg.field("set") {
                let untold = msg.field("untold").map(|names| names.items().to_vec()).unwrap_or_default();
                self.world.taken(&name, *set, &untold, kind == "assign");
            }
            if let Some(heard) = msg.field("heard") {
                let id = |id: &'_ Value| if let Value::Text(id) = id { Some(id.to_string()) } else { None };
                let ids: Vec<String> = heard.items().iter().filter_map(id).collect();
                self.world.heard(&name, ids.iter().map(String::as_str));
            }
            let args = || msg.field("args").unwrap().items().to_vec();
            match kind.as_str() {
                "hello" => self.hello(at, &name, &msg),
                "call" => {
                    let id = field_text(&msg, "id");
                    self.call(at, &field_text(&msg, "name"), args(), Some(&id));
                    self.send(at, &record(vec![("k", Value::text("ok")), ("id", Value::text(id.as_str()))]));
                }
                "go" => self.go(at, &field_text(&msg, "name"), args()),
                "suspend" => self.world.suspend(&name),
                "heard" => {}
                "resume" => {
                    let screen = self.world.screen_name(&name);
                    self.world.presence_moved(&[screen.as_str().into()]);
                    if let Some(sent) = self.world.resume(&name).unwrap() {
                        self.send(at, &sent);
                    }
                }
                // Of a place the window was sent away from meanwhile, it is of nothing.
                "scroll" if !["", self.world.place_of(&name).as_str()].contains(&field_text(&msg, "at").as_str()) => {}
                "scroll" => {
                    self.world.set_scroll(&name, &field_text(&msg, "flow"), field_int(&msg, "offset")).unwrap();
                    let Value::Rec(patch) = self.world.own_patch(&name).unwrap() else { panic!("a patch") };
                    let turn = ("turn".into(), msg.field("turn").unwrap().clone());
                    let fields = patch.fields().into_iter().chain([turn]).collect();
                    self.send(at, &Value::Rec(skelpy_core::value::Rec::sorted(fields)));
                }
                "assign" => {
                    let value = msg.field("value").unwrap().clone();
                    let set = field_text(&msg, "name");
                    self.world.set_local(&name, &set, value);
                    if !self.world.has_presence(&name, &set) {
                        let patch = self.world.own_patch(&name).unwrap();
                        self.send(at, &patch);
                    }
                }
                other => panic!("{other}"),
            }
        }
    }

    fn hello(&mut self, at: usize, name: &str, msg: &Value) {
        let flag = |name: &str| msg.field(name) == Some(&Value::Bool(true));
        self.browsers[at].socket = Socket::Greeted;
        self.world.arrive(name, flag("hidden"));
        let opened = match msg.field("path") {
            Some(Value::Text(path)) => self.world.visit(name, path, &[], false).unwrap() == Visit::Opened,
            _ => true,
        };
        if let Some(Value::Rec(kept)) = msg.field("kept") {
            for (local, value) in kept.fields() {
                self.world.set_local(name, &local, value);
            }
        }
        if let Some(Value::Rec(places)) = msg.field("scrolls") {
            let places: Vec<(Arc<str>, i64)> = places
                .iter()
                .map(|(flow, at)| (flow.clone(), if let Value::Int(at) = at { *at } else { panic!("a place") }))
                .collect();
            self.world.scrolled_to(name, &places);
        }
        let screen = self.world.screen_name(name);
        self.world.presence_moved(&[screen.as_str().into()]);
        let sent = if flag("base") && opened {
            self.world.reconnect(name, field_int(msg, "seq")).unwrap()
        } else {
            self.world.snapshot(name, true).unwrap()
        };
        self.send(at, &sent);
    }

    fn go(&mut self, at: usize, screen: &str, args: Vec<Value>) {
        let name = self.browsers[at].name.clone();
        let from = self.world.screen_name(&name);
        let moved = self.world.go(&name, screen, args, true, None).unwrap();
        self.browsers[at].note = Value::text("");
        let sent = if moved { self.world.snapshot(&name, true) } else { self.world.own_patch(&name) };
        self.send(at, &sent.unwrap());
        self.world.presence_moved(&[from.as_str().into(), screen.into()]);
    }

    fn call(&mut self, at: usize, effect: &str, args: Vec<Value>, id: Option<&str>) {
        let (name, before) = (self.browsers[at].name.clone(), self.world.seq());
        let word = args.first().cloned();
        let (outcome, kept) = self.world.window_call(effect, &name, args, id);
        assert!(outcome.ok(), "{effect}: {outcome:?}");
        self.world.unlock(kept);
        // One sent again, whose answer was lost, ran already.
        if effect == "buy" && self.world.seq() != before {
            self.browsers[at].note = word.unwrap();
        }
        self.committed(before);
        if self.world.has_own(&name) && (self.causes || self.world.seq() == self.turn_from) {
            let patch = self.world.own_patch(&name).unwrap();
            self.send(at, &patch);
        }
    }

    // The end of a turn: what it committed goes out, and some of what each browser was sent reaches it, `most` frames at
    // most for one whose network is slow.
    fn settle(&mut self) {
        if !self.causes && self.world.seq() != self.turn_from {
            self.world.changed_since(self.turn_from);
            self.broadcast();
        }
        for screen in self.world.take_presences() {
            self.world.presence_told(&screen);
            self.broadcast();
        }
        self.turn_from = self.world.seq();
    }

    fn deliver(&mut self, at: usize, most: usize) {
        let browser = &mut self.browsers[at];
        let ready = browser.frames.len().min(most);
        for frame in browser.frames.drain(..ready) {
            for happened in browser.session.receive(&frame) {
                match happened {
                    Happened::Arrived { path, .. } => browser.path = path,
                    Happened::Log { level: "warn" | "error", line } => panic!("{line}"),
                    _ => {}
                }
            }
        }
        if !browser.behind && browser.missed && self.world.is_awake(&browser.name) {
            browser.missed = false;
            let whole = self.world.snapshot(&browser.name, true).unwrap();
            browser.frames.push(codec::encode(&whole).unwrap());
        }
    }
}

// What a window holds is what a window opened now at its place is sent, whatever it was sent before and however: many
// windows call, type, scroll, go from screen to screen, hide, fall behind, lose their connection, and come back, some
// saying where they were only turns after the others were told more, on a built server, whose turns are one patch, and
// on one of `skelpy dev`.
#[test]
fn what_a_window_holds_is_what_one_opened_now_is_sent() {
    let prog = compiled_views("shop", SHOP, &[("Home", SHOP_HOME), ("Shelf", SHOP_SHELF)]);
    let rounds = std::env::var("SKELPY_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(12);
    for round in 0..rounds {
        shop_round(&prog, round);
    }
}

#[allow(clippy::too_many_lines)]
fn shop_round(prog: &Arc<Program>, round: u64) {
    let words = ["a", "b", "c", "d", "e", "f", "g", "h"];
    let mut seed = Seed(round * 977 + 3);
    let mut shop = Shop::new(prog, round % 3 == 2);
    // Two people have two windows each, and the others one.
    for (n, device) in ["anna", "anna", "bruno", "bruno", "carla", "dario", "elena", "fabio"].into_iter().enumerate() {
        shop.browsers.push(Browser {
            session: Session::new(&[], &format!("s{n}")),
            device,
            path: "/".into(),
            name: String::new(),
            frames: Vec::new(),
            socket: Socket::Closed,
            missed: false,
            behind: false,
            hidden: false,
            note: Value::text(""),
        });
        shop.connect(n);
        shop.browsers[n].session.opened("/", &[], &[]);
        shop.receive(n);
    }
    shop.settle();
    for turn in 0..160 {
        for _ in 0..=seed.below(6) {
            let at = usize::try_from(seed.below(8)).unwrap();
            let word = Value::text(words[usize::try_from(seed.below(8)).unwrap()]);
            let (what, n) = (seed.below(24), i64::try_from(seed.below(4)).unwrap());
            if shop.browsers[at].socket == Socket::Closed {
                match what {
                    0..8 => shop.connect(at),
                    8 => {
                        let hidden = &mut shop.browsers[at].hidden;
                        *hidden = !*hidden;
                        let shown = !*hidden;
                        shop.browsers[at].session.visible(shown);
                    }
                    _ => {}
                }
                continue;
            }
            if shop.browsers[at].socket == Socket::Open {
                if what < 8 {
                    let path = shop.browsers[at].path.clone();
                    shop.browsers[at].session.opened(&path, &[], &[]);
                    shop.receive(at);
                }
                continue;
            }
            // One that is behind has its frames wait.
            if shop.browsers[at].behind || shop.browsers[at].missed {
                shop.browsers[at].behind = what < 12;
                continue;
            }
            let order = {
                let Some(Value::List(orders)) = shop.world.read("orders") else { panic!("orders") };
                let count = u64::try_from(orders.len()).unwrap();
                (count > 0).then(|| orders[usize::try_from(seed.below(count)).unwrap()].field("id").unwrap().clone())
            };
            let named = |of: &str, id: &Value| skelpy_core::wire::rows_name(of, std::slice::from_ref(id));
            match (what, order) {
                (0..=2, _) => shop.call(at, "add", vec![word], None),
                (3, Some(id)) => shop.call(at, "bump", vec![id], None),
                (4, Some(id)) => shop.call(at, "take_out", vec![id], None),
                (5..=6, Some(id)) => shop.call(at, "write", vec![id, word], None),
                (7, _) => shop.call(at, "put", vec![word, Value::Int(n)], None),
                (8, _) => shop.call(at, "del", vec![word], None),
                (9, _) => shop.call(at, ["tag", "untag"][usize::from(n == 0)], vec![word], None),
                (10, _) => {
                    shop.browsers[at].session.call("buy", Value::List(vec![word].into()), None, None);
                    shop.receive(at);
                }
                (11, _) => shop.call(at, "jump", vec![Value::Bool(n > 1)], None),
                (12, _) if n == 0 => shop.call(at, "forget_me", Vec::new(), None),
                (13, _) => {
                    let (screen, args) = if n > 1 { ("Home", Vec::new()) } else { ("Shelf", vec![word]) };
                    shop.browsers[at].session.go(screen, Value::List(args.into()), None);
                    shop.receive(at);
                }
                (14..=15, _) => {
                    let (name, value) = match (shop.browsers[at].path.as_str(), n) {
                        ("/", 0) => ("word", word),
                        ("/", _) => ("typing", Value::Bool(n > 1)),
                        _ => ("q", word),
                    };
                    shop.browsers[at].session.assign(name, value);
                    shop.receive(at);
                }
                // Set to what it shows, or before its screen is there, it is not set.
                (22, _) if shop.browsers[at].session.env.get("note").is_some_and(|note| *note != word) => {
                    let place = shop.world.place_of(&shop.browsers[at].name);
                    let browser = &mut shop.browsers[at];
                    if browser.stays_at(&place) {
                        browser.note = word.clone();
                    }
                    browser.session.assign("note", word);
                    assert!(browser.session.take_sent().is_empty(), "a value the server does not read is not told");
                }
                (16..=17, order) => {
                    let nested = order.filter(|_| n == 3).map(|id| named("lines_of", &id));
                    let flow =
                        nested.unwrap_or_else(|| ["all", "last", "found"][usize::try_from(n % 3).unwrap()].into());
                    let to = i64::try_from(seed.below(9)).unwrap();
                    shop.browsers[at].session.move_window(&flow, to);
                    shop.receive(at);
                }
                (18..=19, _) => {
                    let hidden = &mut shop.browsers[at].hidden;
                    *hidden = !*hidden;
                    let shown = !*hidden;
                    shop.browsers[at].session.visible(shown);
                    shop.receive(at);
                }
                (20, _) => shop.browsers[at].behind = true,
                (21, _) => shop.cut(at),
                _ => {}
            }
        }
        shop.settle();
        for at in 0..8 {
            let most = usize::try_from(seed.below(4)).unwrap() * 3;
            shop.deliver(at, most);
            if shop.browsers[at].socket != Socket::Closed {
                shop.receive(at);
            }
        }
        if turn % 40 == 39 {
            shop.agrees(&format!("round {round}, turn {turn}"));
        }
    }
}

impl Shop {
    // Every window there, shown, and sent all it is to be sent: what each holds is its screen as it is sent whole now.
    fn agrees(&mut self, when: &str) {
        for at in 0..self.browsers.len() {
            if self.browsers[at].socket == Socket::Closed {
                self.connect(at);
            }
            if self.browsers[at].socket == Socket::Open {
                let path = self.browsers[at].path.clone();
                self.browsers[at].session.opened(&path, &[], &[]);
                self.receive(at);
            }
            if std::mem::take(&mut self.browsers[at].hidden) {
                self.browsers[at].session.visible(true);
                self.receive(at);
            }
            self.browsers[at].behind = false;
        }
        for _ in 0..2 {
            self.settle();
            for at in 0..self.browsers.len() {
                self.deliver(at, usize::MAX);
                self.receive(at);
            }
        }
        for browser in &mut self.browsers {
            assert!(!self.world.has_untold(&browser.name), "{when}: {} is to be told more", browser.name);
            let whole = self.world.snapshot(&browser.name, true).unwrap();
            let Some(Value::Rec(env)) = whole.field("env") else { panic!("a screen") };
            let held = &browser.session.env;
            for (name, value) in env.iter() {
                let one = held.get(&**name);
                let places = ["all", "last"].map(|flow| (flow, browser.session.offset(flow)));
                assert!(
                    one == Some(value),
                    "{when}: {} at {}, {places:?}, holds {name} as {}, and not {}; {:?} {:?}",
                    browser.name,
                    browser.path,
                    one.map(Value::show).unwrap_or_default(),
                    value.show(),
                    whole.field("scrolls"),
                    whole.field("starts")
                );
            }
            // Of what it keeps and does not tell, it is told nothing again, and it holds what was set last.
            let kept = |name: &&String| env.get(name).is_none() && !name.starts_with("refusal:");
            let mut more: Vec<&str> = held.keys().filter(kept).map(String::as_str).collect();
            more.sort_unstable();
            let own: &[&str] = if browser.path == "/" { &["note", "was"] } else { &["note"] };
            assert_eq!(more, own, "{when}: {} at {}", browser.name, browser.path);
            assert_eq!(held.get("note"), Some(&browser.note), "{when}: the note of {}", browser.name);
            // Where its rows are is said with them.
            for flow in ["all", "last"] {
                let said =
                    [whole.field("scrolls"), whole.field("starts")].into_iter().flatten().find_map(|at| at.field(flow));
                assert_eq!(
                    Value::Int(browser.session.offset(flow)),
                    *said.unwrap_or(&Value::Int(0)),
                    "{when}: {flow} of {} at {}, {:?} {:?}",
                    browser.name,
                    browser.path,
                    whole.field("scrolls"),
                    whole.field("starts")
                );
            }
        }
    }
}

// A window that hid was told of the commits of its own node's log alone, and what a copy of another node changes is in
// none.
#[test]
fn a_hidden_window_of_a_node_is_sent_what_the_copies_of_the_others_changed() {
    let prog = compiled("node", SLOTS, &page("    <p s-for=\"r in app.all key r.id\">{r.title}</p>\n"));
    let names = vec!["a".to_string(), "b".to_string()];
    let node = |name: &str, seed: u32| {
        let placed = skelpy_runtime::cluster::Placed::new(&prog, name, &names).unwrap();
        let mut world = World::on_node(prog.clone(), Ids::Seeded(seed), Arc::new(placed), None, None);
        world.logs.echo = false;
        world.session("w", None);
        world.snapshot("w", true).unwrap();
        world
    };
    let (mut a, mut b) = (node("a", 5), node("b", 6));
    b.suspend("w");
    puts(&mut a, &[("x", "mon")]);
    let copy = a.copy_for(b.copy_up_to("a")).unwrap();
    b.apply_copy("a", &copy);
    let woken = b.resume("w").unwrap().expect("a row came");
    let rows = woken.field("changed").unwrap().field("all").unwrap().field("upsert").unwrap().items();
    assert_eq!(rows.iter().map(|row| field_text(row, "title")).collect::<Vec<_>>(), ["x"]);
    assert!(!b.has_untold("w"));
}

// The rows of an organisation stayed on the screen of a person who was taken out of it.
#[test]
fn a_window_whose_person_leaves_an_organisation_is_sent_its_screen_as_a_stranger_sees_it() {
    let app = format!(
        "{COMPANIES}record Note {{
  id: Id
  text: Text
}}
view NoteRow(Note) {{
  allow anyone
  id
  text
}}
shared texts: List[Note] = []
export flow all(texts) as NoteRow limit 9
export effect write(text: Text) {{
  allow anyone
  let id = Id.new()
  texts[id] <- Note {{ id: id, text: text }}
}}
export effect leave(id: Id) {{
  allow anyone
  drop members[id]
}}
"
    );
    let home =
        "<skelpy setup screen home>\n  outside tenant\n</skelpy>\n\n<template>\n  <main>home</main>\n</template>\n";
    let screen = "<skelpy setup screen>\n  import app\n</skelpy>\n\n<template>\n  <main><p s-for=\"n in app.all key n.id\">{n.text}</p></main>\n</template>\n";
    let mut world = World::new(compiled_views("leave", &app, &[("Home", home), ("Page", screen)]), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("anna", None);
    let Outcome::Done(company) = world.call("found", "anna", vec![Value::text("one")], None) else { panic!("found") };
    assert!(world.go("anna", "Page", Vec::new(), true, Some(company)).unwrap());
    world.snapshot("anna", true).unwrap();
    assert!(world.call("write", "anna", vec![Value::text("ours")], None).ok());
    let patch = world.snapshot("anna", false).unwrap();
    assert_eq!(patch.field("k"), Some(&Value::text("patch")));
    let member = world.read("members").unwrap().items().iter().next().unwrap().field("id").unwrap().clone();
    assert!(world.call("leave", "anna", vec![member], None).ok());
    let sent = world.snapshot("anna", false).unwrap();
    assert_eq!(sent.field("env").and_then(|env| env.field("all")).map(|rows| rows.items().len()), Some(0));
}

// A patch of nothing is worked out once for the windows it is sent to, and each is sent it as its own: of its screen,
// and of where it put its rows.
#[test]
fn a_patch_that_says_nothing_changed_is_each_window_s_own_of_its_screen_and_of_where_it_put_its_rows() {
    let view =
        |word: &str| format!("<skelpy setup screen>\n</skelpy>\n<template>\n  <main>{word}</main>\n</template>\n");
    let (home, room) = (view("home"), view("room"));
    let app = "shared n = 0\nexport effect wait() {\n  allow anyone\n}\n";
    for causes in [true, false] {
        let mut world = World::new(compiled_views("apart", app, &[("Home", &home), ("Room", &room)]), Ids::Seeded(5));
        world.logs.echo = false;
        world.dev.causes = causes;
        for name in ["w", "x", "y"] {
            world.session(name, None);
        }
        assert!(world.go("x", "Room", Vec::new(), true, None).unwrap());
        for name in ["w", "x"] {
            world.snapshot(name, true).unwrap();
        }
        assert!(world.call("wait", "y", vec![], None).ok());
        // Under `skelpy dev` each window is told of each commit; otherwise a window is asked what it was not told.
        let sent = world.fanout(|world| {
            ["w", "x"].map(|name| {
                if causes { world.news(name).unwrap().unwrap() } else { world.snapshot(name, false).unwrap() }
            })
        });
        assert_eq!([field_text(&sent[0], "screen"), field_text(&sent[1], "screen")], ["Home", "Room"], "{sent:?}");
        assert!(
            sent.iter().all(|sent| sent.field("k") == Some(&Value::text("patch")) && sent.field("changed").is_none())
        );
    }
    // Of two windows of a screen, the one that put its rows somewhere is told where they are, and the other is not.
    let rows =
        page("    <p s-for=\"r in app.all key r.id\">{r.title}</p>\n").replace("  presence typing = false\n", "");
    let mut world = World::new(
        compiled("placed", &format!("{SLOTS}export effect wait() {{\n  allow anyone\n}}\n"), &rows),
        Ids::Seeded(5),
    );
    world.logs.echo = false;
    for name in ["w", "x", "y"] {
        world.session(name, None);
    }
    puts(&mut world, &[("a", "mon"), ("b", "tue")]);
    for name in ["w", "x"] {
        world.snapshot(name, true).unwrap();
    }
    // As one that connects again says where it had put them, before it is sent them from there.
    world.scrolled_to("w", &[("all".into(), 1)]);
    assert!(world.call("wait", "y", vec![], None).ok());
    let sent = world.fanout(|world| ["w", "x"].map(|name| world.snapshot(name, false).unwrap()));
    assert_eq!(sent[0].field("scrolls").and_then(|at| at.field("all")), Some(&Value::Int(1)), "{sent:?}");
    assert!(sent[1].field("scrolls").is_none(), "{sent:?}");
}

// A frame of a screen says of the window and of its person only what there is to say: the effects whose messages are not
// delivered yet, that the person was forgotten, and what the server reads of what the window keeps. It leaves out each
// there is none of, which a window reads as none.
#[test]
fn a_frame_says_what_is_open_what_it_tells_and_that_its_person_was_forgotten_and_leaves_out_what_there_is_none_of() {
    let app = "export shared rung = 0
export effect plan() {
  allow anyone
  let once = Id.new()
  after 15.min ring() key once else nothing
}
effect ring() {
  allow caller == clock
  rung <- rung + 1
}
export effect leave() {
  allow anyone
  forget caller
}
";
    let view = |keeps: &str| {
        format!(
            "<skelpy setup screen>\n  import app\n{keeps}</skelpy>\n\n<template>\n  <main>{{app.rung}}</main>\n</template>\n"
        )
    };
    // What the first screen keeps the server reads nothing of, and the other's presence it does.
    let (home, room) = (view("  local draft = \"\"\n"), view("  presence typing = false\n"));
    let mut world = World::new(compiled_views("said", app, &[("Home", &home), ("Room", &room)]), Ids::Seeded(5));
    world.logs.echo = false;
    // A clock that stands still, so what is due later stays to be delivered.
    world.start_clock(|| 1_766_488_320_000);
    for name in ["w", "x"] {
        world.session(name, None);
    }
    let beside = ["open", "forgotten", "tells", "scrolls", "starts"];
    let says = |frame: &Value| beside.iter().filter(|name| frame.field(name).is_some()).copied().collect::<Vec<_>>();
    let list = |names: &[&str]| Value::List(names.iter().map(|name| Value::text(*name)).collect());
    let none: [&str; 0] = [];
    for name in ["w", "x"] {
        assert_eq!(says(&world.snapshot(name, true).unwrap()), none);
    }
    // The message of `plan` waits a quarter of an hour: the effect is open for the person who called it, and no other.
    assert!(world.call("plan", "w", vec![], None).ok());
    let [w, x] = ["w", "x"].map(|name| world.snapshot(name, false).unwrap());
    assert_eq!((says(&w), w.field("open")), (vec!["open"], Some(&list(&["plan"]))));
    assert_eq!(says(&x), none);
    assert_eq!(world.snapshot("w", true).unwrap().field("open"), Some(&list(&["plan"])));
    // A screen that keeps a presence tells it.
    assert!(world.go("x", "Room", Vec::new(), true, None).unwrap());
    let whole = world.snapshot("x", true).unwrap();
    assert_eq!((says(&whole), whole.field("tells")), (vec!["tells"], Some(&list(&["typing"]))));
    // A person forgotten is told so, in the patch and in the screen whole, and another is told nothing of it.
    assert!(world.call("leave", "w", vec![], None).ok());
    let [w, x] = ["w", "x"].map(|name| world.snapshot(name, false).unwrap());
    assert_eq!(w.field("forgotten"), Some(&Value::Bool(true)));
    assert_eq!(says(&x), none);
    assert_eq!(world.snapshot("w", true).unwrap().field("forgotten"), Some(&Value::Bool(true)));
}
