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
    compiled_views(name, app, &[("Page", page)])
}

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
        std::fs::write(dir.join(format!("{view}.skyview")), text).unwrap();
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
    assert!(patch.field("changed").unwrap().field(&mon).is_none());
    let gone = world.read("slots").unwrap().items().iter().next().unwrap().field("id").unwrap().clone();
    assert!(world.call("take_out", "w", vec![gone], None).ok());
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert_eq!(changed.field(&mon), Some(&Value::None));
    assert!(changed.field(&tue).is_none());
}

#[test]
fn a_window_that_reads_its_own_rows_in_a_value_alone_is_not_sent_another_s() {
    let body = "    <p s-if=\"first(app.mine) { r in true } is some(r)\">{r.title}</p>\n";
    let mut world = World::new(compiled("mine", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    for name in ["w", "x"] {
        world.session(name, None);
        world.snapshot(name, true).unwrap();
    }
    puts(&mut world, &[("a", "mon")]);
    let sent = world.fanout(|world| ["w", "x"].map(|name| world.snapshot(name, false).unwrap()));
    assert!(sent[0].field("changed").unwrap().field("mine").is_some());
    assert!(sent[1].field("changed").unwrap().field("mine").is_none(), "{:?}", sent[1]);
}

#[test]
fn a_window_shown_again_is_sent_nothing_when_nothing_changed_and_what_was_set_meanwhile() {
    let body = "    <p s-for=\"r in app.all key r.id\">{r.title}</p>\n";
    let mut world = World::new(compiled("shown", SLOTS, &page(body)), Ids::Seeded(5));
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
    let body = "    <p s-if=\"typing\">typing, {presence.count} of {count(app.all) { r in true }}</p>\n";
    let mut world = World::new(compiled("presence", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    for name in ["w", "x"] {
        world.session(name, None);
    }
    world.set_local("x", "typing", Value::Bool(true)).unwrap();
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
    let body = "    <ul><li s-for=\"d in ['mon', 'tue']\"><b s-for=\"r in app.by_day(d) key r.id\">{r.title}</b></li></ul>\n    <p s-if=\"first(app.all) { r in true } is some(f)\"><i s-for=\"r in app.by_day(f.on) key r.id\">{r.title}</i></p>\n";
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
            skelpy_runtime::world::Outcome::Done(company) => company,
            other => panic!("{other:?}"),
        };
        assert!(world.go(name, "Page", Vec::new(), true, Some(company)).unwrap());
    }
    world.set_local("bruno", "typing", Value::Bool(true)).unwrap();
    let sent = world.snapshot("anna", true).unwrap();
    let env = sent.field("env").unwrap();
    assert_eq!(env.field("typing"), Some(&Value::Bool(false)));
    let presence = env.field("presence").unwrap();
    assert_eq!(presence.field("count"), Some(&Value::Int(1)));
    assert_eq!(presence.field("at").map(|at| at.items().len()), Some(0));
}

#[test]
fn a_window_is_sent_the_totals_its_screen_reads_and_each_again_when_it_changes() {
    let body = "    <p>{count(app.all) { r in true }} and {count(app.mine) { r in true where r.on == q }}</p>\n";
    let mut world = World::new(compiled("totals", SLOTS, &page(body)), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("w", None);
    let whole = world.snapshot("w", true).unwrap();
    let env = whole.field("env").unwrap();
    assert_eq!((env.field("all#Page.1"), env.field("mine#Page.2")), (Some(&Value::Int(0)), Some(&Value::Int(0))));
    // Over every row the window may see, and not the five it is sent.
    puts(&mut world, &[("a", "mon"), ("b", "mon"), ("c", "mon"), ("d", "mon"), ("e", "mon"), ("f", "tue")]);
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert_eq!(changed.field("all#Page.1"), Some(&Value::Int(6)));
    assert_eq!(changed.field("mine#Page.2"), Some(&Value::Int(0)));
    // A value of the window a total reads changes that total alone.
    world.set_local("w", "q", Value::text("mon")).unwrap();
    let patch = world.snapshot("w", false).unwrap();
    let changed = patch.field("changed").unwrap();
    assert_eq!((changed.field("all#Page.1"), changed.field("mine#Page.2")), (None, Some(&Value::Int(5))));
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
        if let Some(sent) = patch.field("env").or(patch.field("changed")).unwrap().field("all") {
            *held = if is_delta(sent) { apply_delta(Some(held), sent) } else { sent.clone() };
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
  prices <- fold([0, 1, 2, 3, 4, 5, 6, 7, 8, 9], prices) { tens, a in
    fold([0, 1, 2, 3, 4, 5, 6, 7, 8, 9], tens) { held, b in held.with(from + a * 10 + b, a) }
  }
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
        let said = patch.field("env").or(patch.field("changed")).unwrap();
        for (held, name) in held.iter_mut().zip(names) {
            if let Some(sent) = said.field(name) {
                *held = if is_delta(sent) { apply_delta(Some(held), sent) } else { sent.clone() };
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
