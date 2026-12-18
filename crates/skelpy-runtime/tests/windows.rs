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

// What a window is sent of its flows, held to what it is to hold: windows that keep their flows as a browser does,
// each patch's deltas applied, are held after every step to the flows a twin world, sent the same, shows its own
// windows whole. Commits sent to every window at once, a value typed that one flow reads, and scrolls.

fn compiled(name: &str, app: &str, page: &str) -> Arc<Program> {
    // A folder of its own for each program, as the tests run at once.
    static MADE: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("skelpy-windows-{name}-{}-{made}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).unwrap();
    std::fs::write(dir.join("app.sky"), app).unwrap();
    std::fs::write(dir.join("Page.skyview"), page).unwrap();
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
            let next = if is_delta(value) { apply_delta(self.0.get(flow), value) } else { value.clone() };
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
                world.set_local(windows[one], local, value.clone()).unwrap();
                twin.set_local(windows[one], local, value).unwrap();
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
    world.set_local("anna", "q", Value::text("a")).expect("q is set");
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

// The least time of a run of `times` calls, of five runs: what the machine's other work leaves out.
fn time<T>(times: u32, mut body: impl FnMut() -> T) -> std::time::Duration {
    std::hint::black_box(body());
    (0..5)
        .map(|_| {
            let started = std::time::Instant::now();
            for _ in 0..times {
                std::hint::black_box(body());
            }
            started.elapsed() / times
        })
        .min()
        .unwrap_or_default()
}

// A commit of one row costs a window of 1000 rows less than ten times one of 100: the rows its view showed before are
// taken as they were, and its delta compares them where they are.
#[test]
fn a_commit_and_its_patch_to_a_window_of_a_thousand_rows_cost_less_than_ten_of_one_of_a_hundred() {
    let mut measured = Vec::new();
    for limit in [100, 1000] {
        let mut world = filled(limit, 3000);
        let mut n = 10_000;
        measured.push(time(30, || {
            n += 1;
            assert!(world.call("add", "anna", vec![Value::Int(n)], None).ok());
            world.snapshot("anna", false).expect("a patch")
        }));
    }
    assert!(measured[1] < measured[0] * 10, "1000 rows {:?}, 100 rows {:?}", measured[1], measured[0]);
}

// A window that connects again on a new socket holds what it drew and is sent what changed since: of a flow the server
// sent it nothing of yet, the rows whole, and not nothing.
#[test]
fn a_window_sent_no_rows_of_a_flow_yet_is_sent_them_whole() {
    let mut world = filled(100, 10);
    world.session("again", None);
    world.set_local("again", "q", Value::text("a")).expect("q is set");
    assert!(world.call("add", "anna", vec![Value::Int(5)], None).ok());
    let patch = world.snapshot("again", false).unwrap();
    let up = patch.field("changed").and_then(|changed| changed.field("up")).expect("up is sent");
    assert!(!is_delta(up) && up.items().len() == 11, "{}", up.show());
}
