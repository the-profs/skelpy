//! What the Rust world costs, on the programs of the first build's benches (`bench/*.ts`), each measured the same way:
//! the median of many calls, each with every window sent what changed, at a small and a large state. `cargo bench -p
//! skelpy-runtime --bench world [name...]` prints each, and fails when the large costs more than its bound times the
//! small, which is how a cost that grows with the state shows up. CI runs it.

use skelpy_core::check::program::Program;
use skelpy_core::value::{Value, codec};
use skelpy_runtime::world::{Ids, World};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

// A program of a module and its views, written to a folder of its own and read as a server reads it.
fn program(name: &str, files: &[(&str, &str)]) -> Arc<Program> {
    let dir = std::env::temp_dir().join(format!("skelpy-bench-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).unwrap();
    for (file, text) in files {
        std::fs::write(dir.join(file), text).unwrap();
    }
    let source = std::fs::read_to_string(dir.join("app.sky")).unwrap();
    let source = skelpy_core::syntax::lexer::read_source(&source);
    let tree = skelpy_runtime::disk::DiskTree::new(PathBuf::from(&dir));
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false);
    let _ = std::fs::remove_dir_all(&dir);
    Arc::new(prog.0.unwrap_or_else(|err| panic!("{name} compiles: {err:?}")))
}

// A program whose one screen, Page, reads the module as `app`.
fn with_page(name: &str, source: &str, template: &str) -> Arc<Program> {
    let setup = if template.contains("app.") { "  import app\n" } else { "" };
    let page = format!("<skelpy setup screen home>\n{setup}</skelpy>\n\n<template>\n  {template}\n</template>\n");
    program(name, &[("app.sky", source), ("Page.skyview", &page)])
}

fn world(prog: Arc<Program>) -> World {
    let mut world = World::new(prog, Ids::Seeded(1));
    world.logs.echo = false;
    world
}

fn call(world: &mut World, effect: &str, who: &str, args: Vec<Value>) {
    let outcome = world.call(effect, who, args, None);
    assert!(outcome.ok(), "{effect} as {who}: {outcome:?}");
}

// How many calls a bench's sample is, 2000 unless `SKELPY_BENCH_SAMPLE` says, as a profiler that runs it slowly asks.
fn samples() -> usize {
    std::env::var("SKELPY_BENCH_SAMPLE").ok().and_then(|n| n.parse().ok()).unwrap_or(2000)
}

// The median of what an effect takes, asked by twenty-one people once each: one alone would go over the arguments a
// person may send in an hour.
fn asked_by_many(world: &mut World, effect: &str, args: &[Value]) -> f64 {
    let people = (0..21).map(|n| format!("user{n}"));
    median(people.map(|who| timed(|| call(world, effect, &who, args.to_vec()))).collect())
}

// The median of a sample, in milliseconds.
fn median(mut times: Vec<f64>) -> f64 {
    times.sort_by(f64::total_cmp);
    times[times.len() / 2]
}

// What each of some that are set beside one another costs, the least of a few rounds in which they take turns: a machine
// that slows down for a while slows one round of them all, and not one of them alone.
fn in_turns(of: usize, mut cost: impl FnMut(usize) -> f64) -> Vec<f64> {
    let mut least = vec![f64::INFINITY; of];
    for _ in 0..5 {
        for (at, least) in least.iter_mut().enumerate() {
            *least = least.min(cost(at));
        }
    }
    least
}

fn timed(body: impl FnOnce()) -> f64 {
    let start = Instant::now();
    body();
    start.elapsed().as_secs_f64() * 1000.0
}

// Every window sent what changed, when something it is shown did, each patch as its bytes; the bytes of the last.
fn send_all(world: &mut World, names: &[String]) -> usize {
    world.fanout(|world| {
        let mut bytes = 0;
        for name in names {
            if let Some(patch) = world.news(name).expect("a patch") {
                bytes = codec::encode(&patch).expect("its bytes").len();
            }
        }
        bytes
    })
}

// A bench by its name.
type Named = (&'static str, fn(&mut Bench));

struct Bench {
    failed: bool,
}

impl Bench {
    fn ratio(&mut self, what: &str, ratio: f64, limit: f64) {
        println!("  ratio: {ratio:.2} (limit {limit})");
        if ratio > limit {
            eprintln!("  {what}");
            self.failed = true;
        }
    }
}

fn commit(bench: &mut Bench) {
    println!("commit");
    let source = "export shared stock = 0\neffect restock() {\n  allow anyone\n  stock <- stock + 1\n}\n";
    let mut world = world(with_page("commit", source, "<p>{app.stock}</p>"));
    let sample =
        |world: &mut World| median((0..101).map(|_| timed(|| call(world, "restock", "anna", Vec::new()))).collect());
    while world.log().len() < 200 {
        call(&mut world, "restock", "anna", Vec::new());
    }
    let early = sample(&mut world);
    while world.log().len() < 6400 {
        call(&mut world, "restock", "anna", Vec::new());
    }
    let late = sample(&mut world);
    println!("  commit at 200 events: {early:.4} ms\n  commit at 6400 events: {late:.4} ms");
    bench.ratio("a commit got slower as the log grew", late / early.max(0.005), 4.0);
}

const CARDS: &str = "record Item {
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
shared items = []
export flow cards(items) as Card limit 100
effect add(label: Text) {
  allow anyone
  items[caller] <- Item { id: caller, label: label, n: 0 }
}
effect bump() {
  allow anyone
  if items[caller] is some(held) {
    items[caller].n <- held.n + 1
  }
}
";

fn fanout(bench: &mut Bench) {
    println!("fanout");
    let cost = |rows: usize, shown: bool| {
        let mut world = world(with_page("fanout", CARDS, r#"<p s-for="c in app.cards key c.id">{c.label} {c.n}</p>"#));
        for i in 0..rows {
            call(&mut world, "add", &format!("row{i}"), vec![Value::text(format!("label {i}"))]);
        }
        let names: Vec<String> = (0..300).map(|i| format!("window{i}")).collect();
        for name in &names {
            world.session(name, None);
            world.snapshot(name, true).expect("a snapshot");
        }
        let mut bytes = 0;
        let times = (0..31)
            .map(|i| {
                timed(|| {
                    let row = if shown { i } else { rows - 1 - i };
                    call(&mut world, "bump", &format!("row{row}"), Vec::new());
                    bytes = send_all(&mut world, &names);
                })
            })
            .collect();
        (median(times), bytes)
    };
    let (early, small) = cost(500, true);
    let (late, large) = cost(8000, true);
    let (unseen, none) = cost(8000, false);
    assert_eq!(none, 0, "a window is sent a change it is not shown");
    println!("  row update to 300 windows, 500 rows: {early:.3} ms, {small} bytes a patch");
    println!("  row update to 300 windows, 8000 rows: {late:.3} ms, {large} bytes a patch");
    println!("  row update none of 300 windows is shown, 8000 rows: {unseen:.3} ms");
    bench.ratio("reaching the windows got slower as the collection grew", late / early.max(0.05), 4.0);
}

// An entry of a map written and sent to the windows that show the map, when it holds few and when it holds many.
fn table(bench: &mut Bench) {
    println!("table");
    let source = "export shared prices: Map[Int, Int] = [:]
effect fill(from: Int, by: List[Int]) {
  allow anyone
  prices <- by.fold(prices, |held, n| held.with(from + n, n))
}
effect price(product: Int, cents: Int) {
  allow anyone
  prices[product] <- cents
}
";
    let cost = |entries: i64| {
        let mut world = world(with_page("table", source, "<p>{app.prices.length()}</p>"));
        let by = Value::List((0..500).map(Value::Int).collect());
        for from in 0..entries / 500 {
            call(&mut world, "fill", "anna", vec![Value::Int(from * 500), by.clone()]);
        }
        let names: Vec<String> = (0..300).map(|i| format!("window{i}")).collect();
        for name in &names {
            world.session(name, None);
            world.snapshot(name, true).expect("a snapshot");
        }
        let mut bytes = 0;
        let times = (0..31)
            .map(|i| {
                timed(|| {
                    call(&mut world, "price", "anna", vec![Value::Int(i * 13), Value::Int(-i)]);
                    bytes = send_all(&mut world, &names);
                })
            })
            .collect();
        (median(times), bytes)
    };
    let (small, few) = cost(500);
    let (large, many) = cost(50_000);
    println!("  an entry written and sent to 300 windows, 500 entries: {small:.3} ms, {few} bytes a patch");
    println!("  an entry written and sent to 300 windows, 50000 entries: {large:.3} ms, {many} bytes a patch");
    bench.ratio("an entry of a map got slower to write and send as the map grew", large / small.max(0.05), 4.0);
}

// A shelf of stones, each known by its id, their labels, the weights seen, and how many stones are in each heap, with
// an effect for each way one thing is written to one of them.
const SHELF: &str = "record Stone {
  id: Id
  weight: Int
  name: Text
}
shared stones: List[Stone] = []
shared labels: List[Text] = []
shared seen: Set[Int] = Set.of([])
shared heaps: Map[Int, Int] = [:]
pure stone(at: Int) -> List[Stone] {
  let some(id) = Id.parse(\"{at}\".pad_start(32, \"0\")) else { return [] }
  [Stone { id: id, weight: at, name: \"stone {at}\" }]
}
effect fill(from: Int, to: Int) locks stones locks labels commits 1.mib {
  allow anyone
  stones <- stones + (from..to).flat_map(|at| stone(at))
  labels <- labels + (from..to).map(|at| \"label {at}\")
  seen <- (from..to).fold(seen, |all, at| all.with(at))
  heaps <- (from..to).fold(heaps, |all, at| all.with(at, 5))
}
effect add(weight: Int) locks stones {
  allow anyone
  let id = Id.new()
  stones <- stones + [Stone { id: id, weight: weight, name: \"new\" }]
}
effect front(weight: Int) locks stones {
  allow anyone
  let id = Id.new()
  stones <- [Stone { id: id, weight: weight, name: \"new\" }] + stones
}
effect among(weight: Int) locks stones {
  allow anyone
  let id = Id.new()
  let at = stones.length() / 2
  stones <- stones.slice(0, at) + [Stone { id: id, weight: weight, name: \"new\" }] + stones.skip(at)
}
effect label(name: Text) locks labels {
  allow anyone
  labels <- labels + [name]
}
effect between(name: Text) locks labels {
  allow anyone
  let at = labels.length() / 2
  labels <- labels.slice(0, at) + [name] + labels.skip(at)
}
effect out(many: Int) locks labels {
  allow anyone
  let at = labels.length() / 2
  labels <- labels.slice(0, at) + labels.skip(at + many)
}
effect see(n: Int) {
  allow anyone
  seen <- seen.with(n)
}
effect put(heap: Int, n: Int) {
  allow anyone
  heaps[heap] <- n
}
";

// One thing written to what holds many: a row put after the rows of a collection, one put before them, and one put in
// the middle of them, between its two parts; a text after the texts of a list, one in the middle of them, and one
// taken out of the middle; a member in a set; and an entry in a map. Each is a write of the whole, as
// `stones <- stones + [stone]` is, when there are a thousand and when there are a hundred thousand, the calls of each
// kind one after another on the same state, as a server gets them. Each is held to the cost of what it changes.
fn writes(bench: &mut Bench) {
    println!("writes");
    let kinds = [
        ("add", "a row put after those of a collection"),
        ("front", "a row put before those of a collection"),
        ("among", "a row put in the middle of a collection"),
        ("label", "a text put after those of a list"),
        ("between", "a text put in the middle of a list"),
        ("out", "a text taken out of the middle of a list"),
        ("see", "a member put in a set"),
        ("put", "an entry of a map written"),
    ];
    // What each is given at a turn, no two of which are one, so that every call writes: a weight, a text, a number
    // not seen yet, or a heap and how many it holds.
    let turns = std::cell::Cell::new(0_i64);
    let given = |effect: &str| {
        let turn = turns.replace(turns.get() + 1);
        match effect {
            "label" | "between" => vec![Value::text(format!("new {turn}"))],
            "out" => vec![Value::Int(1)],
            "see" => vec![Value::Int(-1 - turn)],
            "put" => vec![Value::Int(turn % 1_000), Value::Int(turn + 6)],
            _ => vec![Value::Int(turn)],
        }
    };
    let held = |many: i64| {
        let mut world = world(with_page("writes", SHELF, "<p>x</p>"));
        for from in (0..many).step_by(2_000) {
            call(&mut world, "fill", "anna", vec![Value::Int(from), Value::Int((from + 2_000).min(many))]);
        }
        // What a server works out once of a collection, the first time it writes it, is not what a write costs.
        for (effect, _) in kinds {
            call(&mut world, effect, "anna", given(effect));
        }
        world
    };
    let sizes = [1_000, 100_000];
    let mut worlds = sizes.map(held);
    let costs = in_turns(kinds.len() * sizes.len(), |at| {
        let ((effect, _), world) = (kinds[at / sizes.len()], &mut worlds[at % sizes.len()]);
        let sample = (0..101).map(|_| given(effect)).map(|args| timed(|| call(world, effect, "bruno", args)));
        median(sample.collect())
    });
    for ((_, what), cost) in kinds.iter().zip(costs.chunks(sizes.len())) {
        let (small, large) = (cost[0], cost[1]);
        println!("  {what}, with 1000: {small:.4} ms\n  {what}, with 100000: {large:.4} ms");
        bench.ratio(&format!("{what} got dearer as what holds it grew"), large / small.max(0.002), 4.0);
    }
}

// The loans of a library, each of a book to a reader, three in four of them given back.
const LOANS: &str = "record Loan {
  id: Id
  book: Int
  reader: Int
  back: Bool
}
shared loans: List[Loan] = []
pure loan(book: Int, reader: Int, back: Bool) -> List[Loan] {
  if Id.parse(\"{book}\".pad_start(32, \"0\")) is some(id) { [Loan { id: id, book: book, reader: reader, back: back }] } else { [] }
}
effect fill(from: Int, to: Int) locks loans commits 1.mib {
  allow anyone
  loans <- loans + (from..to).flat_map(|at| loan(at, at / 4, at % 4 > 0))
}
effect lend(book: Int, reader: Int) -> Int locks loans {
  allow anyone
  let held = loans.count(|one| one.reader == reader and one.back == false)
  if loans.any(|one| one.book == book and one.back == false) {
    reject \"the book is out\"
  }
  loans <- loans + loan(book, reader, false)
  held
}
";

// A book lent, which asks the loans for those of the reader and for those of the book, and writes one: the call finds
// them through the indexes of the two fields, which its write brings on, so it costs the same with a thousand loans and
// with a hundred thousand.
fn found(bench: &mut Bench) {
    println!("found");
    let turns = std::cell::Cell::new(0_i64);
    let lent = |many: i64| {
        let turn = turns.replace(turns.get() + 1);
        vec![Value::Int(many + turn), Value::Int(turn % (many / 4))]
    };
    let held = |many: i64| {
        let mut world = world(with_page("found", LOANS, "<p>x</p>"));
        for from in (0..many).step_by(2_000) {
            call(&mut world, "fill", "anna", vec![Value::Int(from), Value::Int((from + 2_000).min(many))]);
        }
        // The index of a field is made the second time the collection is asked by it, which is not what a call costs.
        for _ in 0..3 {
            call(&mut world, "lend", "anna", lent(many));
        }
        world
    };
    let sizes = [1_000, 100_000];
    let mut worlds = sizes.map(held);
    let costs = in_turns(sizes.len(), |at| {
        let (many, world) = (sizes[at], &mut worlds[at]);
        median((0..101).map(|_| lent(many)).map(|args| timed(|| call(world, "lend", "bruno", args))).collect())
    });
    println!(
        "  a book lent, with 1000 loans: {:.4} ms\n  a book lent, with 100000 loans: {:.4} ms",
        costs[0], costs[1]
    );
    let what = "a call that finds rows by what a field holds got dearer as the collection grew";
    bench.ratio(what, costs[1] / costs[0].max(0.002), 4.0);
}

fn outbox(bench: &mut Bench) {
    println!("outbox");
    let source = "record Line {
  id: Id
  qty: Int
}
record Cart {
  id: Id
  lines: List[Line]
}
shared carts: List[Cart] = []
effect fill() {
  allow anyone
  let a = Line { id: Id.new(), qty: 1 }
  let b = Line { id: Id.new(), qty: 2 }
  let c = Line { id: Id.new(), qty: 3 }
  let d = Line { id: Id.new(), qty: 4 }
  carts[caller] <- Cart { id: caller, lines: [a, b, c, d, a, b, c, d, a, b] }
}
effect checkout() {
  allow anyone
  if carts[caller] is some(cart) {
    for line in cart.lines limit 10 {
      after 1.day take(line.qty) key line.id else short(caller)
    }
  }
}
effect take(qty: Int) {
  allow caller == clock
}
effect short(who: Id) {
  allow caller == clock
}
";
    let mut world = world(with_page("outbox", source, "<p>x</p>"));
    world.delivery.auto = false;
    let mut people = 0;
    let mut sample = |world: &mut World| {
        median(
            (0..101)
                .map(|_| {
                    let who = format!("p{people}");
                    people += 1;
                    call(world, "fill", &who, Vec::new());
                    timed(|| call(world, "checkout", &who, Vec::new()))
                })
                .collect(),
        )
    };
    let early = sample(&mut world);
    for i in 0..1900 {
        let who = format!("q{i}");
        call(&mut world, "fill", &who, Vec::new());
        call(&mut world, "checkout", &who, Vec::new());
    }
    let late = sample(&mut world);
    println!("  a checkout of 10 messages with 1010 waiting: {early:.4} ms");
    println!("  a checkout of 10 messages with {} waiting: {late:.4} ms", world.waiting().len());
    bench.ratio("a commit that sends messages got slower as messages waited", late / early.max(0.005), 4.0);
}

// The program of the tenant bench with organisations, and the same without.
fn tenant_sources() -> (String, String) {
    let records = "record Item {
  id: Id
  label: Text
}
view Card(Item) {
  allow anyone
  id
  label
}
";
    let kept = format!(
        "record Org {{
  id: Id
  name: Text
}}
record Member {{
  id: Id
  person: Id
}}
{records}
shared orgs: List[Org] = []
shared members: List[Member] = []
shared items: List[Item] = []
tenant Org members Member
flow all_items(items) as Card limit 20 sort label
effect open_org(name: Text) -> Id outside tenant {{
  allow anyone
  let id = Id.new()
  orgs[id] <- Org {{ id: id, name: name }}
  after 0.ms join(caller)
  id
}}
effect join(person: Id) {{
  allow caller == clock
  let id = Id.new()
  members[id] <- Member {{ id: id, person: person }}
}}
effect add(label: Text) {{
  allow anyone
  let id = Id.new()
  items[id] <- Item {{ id: id, label: label }}
}}
"
    );
    let plain = format!(
        "{records}
shared items: List[Item] = []
flow all_items(items) as Card limit 20 sort label
effect add(label: Text) {{
  allow anyone
  let id = Id.new()
  items[id] <- Item {{ id: id, label: label }}
}}
"
    );
    (kept, plain)
}

fn tenant(bench: &mut Bench) {
    println!("tenant");
    let (kept, plain) = tenant_sources();
    let view = |name: &str, setup: &str, body: &str| {
        format!(
            "<skelpy setup screen{}>\n{setup}</skelpy>\n\n<template>\n  <main>{body}</main>\n</template>\n",
            if name == "Start" { " home" } else { "" }
        )
    };
    let cost = |source: &str, tenant: bool, rows: usize, organisations: usize| {
        let items = view("Items", "", r#"<p s-for="c in all_items key c.id">{c.label}</p>"#);
        let start = view("Start", "  outside tenant\n", "<p>start</p>");
        let mut files = vec![("app.sky", source), ("Items.skyview", items.as_str())];
        if tenant {
            files.push(("Start.skyview", start.as_str()));
        }
        let mut world = world(program("tenant", &files));
        let names: Vec<String> = (0..organisations).map(|o| format!("p{o}")).collect();
        let mut ids = Vec::new();
        for (o, name) in names.iter().enumerate() {
            world.session(name, None);
            if tenant {
                let skelpy_runtime::world::Outcome::Done(id) =
                    world.call("open_org", name, vec![Value::text(format!("org {o}"))], None)
                else {
                    panic!("open_org failed")
                };
                ids.push(id);
            }
        }
        world.advance(1).unwrap();
        for (o, name) in names.iter().enumerate() {
            assert!(world.go(name, "Items", Vec::new(), true, ids.get(o).cloned()).unwrap(), "go failed");
            world.snapshot(name, true).unwrap();
        }
        for i in 0..rows {
            call(&mut world, "add", &names[i % organisations], vec![Value::text(format!("label {i}"))]);
        }
        median(
            (0..samples())
                .map(|i| {
                    timed(|| {
                        call(&mut world, "add", &names[i % organisations], vec![Value::text(format!("label {i}"))]);
                        send_all(&mut world, &names);
                    })
                })
                .collect(),
        )
    };
    // A call in an organisation costs its rows, and not every organisation's: ten times the rows, the same cost.
    if std::env::var("SKELPY_BENCH_KEPT").is_err() {
        let without = cost(&plain, false, 20000, 100);
        println!("  a call among 20000 rows, 100 windows, no tenant: {without:.3} ms");
    }
    let few = cost(&kept, true, 2000, 100);
    let many = cost(&kept, true, 20000, 100);
    println!("  a call among 2000 rows of 100 organisations, a window in each: {few:.3} ms");
    println!("  a call among 20000 rows of 100 organisations, a window in each: {many:.3} ms");
    let wide = cost(&kept, true, 20000, 1000);
    println!("  a call among 20000 rows of 1000 organisations, a window in each: {wide:.3} ms");
    bench.ratio("a call in an organisation costs more than the organisation's rows", many / few.max(0.05), 3.0);
}

fn mine(bench: &mut Bench) {
    println!("mine");
    let source = CARDS.replace(
        "export flow cards(items) as Card limit 100",
        "export flow mine(items) as Card limit 1 where id == caller",
    );
    let cost = |rows: usize| {
        let mut world = world(with_page("mine", &source, r#"<p s-for="c in app.mine key c.id">{c.label} {c.n}</p>"#));
        for i in 0..rows {
            call(&mut world, "add", &format!("row{i}"), vec![Value::text(format!("label {i}"))]);
        }
        let names: Vec<String> = (0..300).map(|i| format!("row{}", rows - 1 - i)).collect();
        for name in &names {
            world.session(name, None);
            world.snapshot(name, true).expect("a snapshot");
        }
        median(
            (0..21)
                .map(|i| {
                    timed(|| {
                        call(&mut world, "bump", &names[i % names.len()], Vec::new());
                        send_all(&mut world, &names);
                    })
                })
                .collect(),
        )
    };
    let (early, late) = (cost(500), cost(8000));
    println!("  commit to 300 personal windows, 500 rows: {early:.3} ms");
    println!("  commit to 300 personal windows, 8000 rows: {late:.3} ms");
    bench.ratio("a personal window got slower as the collection grew", late / early.max(0.05), 4.0);
}

const ROOMS: &str = "record Message {
  id: Id
  room: Text
  text: Text
  n: Int
}
view Line(Message) {
  allow anyone
  id
  room
  text
  n
}
shared messages: List[Message] = []
export flow last(messages, of: Text) as Line limit 50 from end where room == of and n >= 0
export flow top(messages, of: Text) as Line limit 20 where room == of and n > 0 sort n desc
effect say(room: Text, text: Text, n: Int) {
  allow anyone
  let id = Id.new()
  messages[id] <- Message { id: id, room: room, text: text, n: n }
}
";

// A message said in a room, to the windows on it that show its last ones, the ones of most points, and how many points
// they have: it costs the rows the windows show, and not those the room has.
fn room(bench: &mut Bench) {
    println!("room");
    let page = r#"<main><p s-for='m in app.last("a") key m.id'>{m.text}</p>
  <p s-for='m in app.top("a") key m.id'>{m.text}</p>
  <p>{app.top("a").sum(|m| m.n)}</p></main>"#;
    let cost = |rows: usize| {
        let mut world = world(with_page("room", ROOMS, page));
        let say = |world: &mut World, i: usize| {
            let (room, n) = (if i.is_multiple_of(8) { "b" } else { "a" }, i64::try_from(i * 7919 % 1000).unwrap());
            let args = vec![Value::text(room), Value::text(format!("message {i}")), Value::Int(n)];
            call(world, "say", &format!("user{}", i % 50), args);
        };
        for i in 0..rows {
            say(&mut world, i);
        }
        let names: Vec<String> = (0..100).map(|i| format!("w{i}")).collect();
        for name in &names {
            world.session(name, None);
            world.snapshot(name, true).expect("a snapshot");
        }
        median(
            (0..101)
                .map(|i| {
                    timed(|| {
                        say(&mut world, rows + i * 8 + 1);
                        send_all(&mut world, &names);
                    })
                })
                .collect(),
        )
    };
    let (early, late) = (cost(500), cost(20000));
    println!("  a message in a room of 400, 100 windows on it: {early:.3} ms");
    println!("  a message in a room of 17500, 100 windows on it: {late:.3} ms");
    bench.ratio("a message in a room got slower as the room grew", late / early.max(0.05), 4.0);
}

const CUSTOMERS: &str = "record Customer {
  id: Id
  personal name of id: Text
  city: Text
}
shared customers = []
effect join(personal name of caller: Text) {
  allow anyone
  customers[caller] <- Customer { id: caller, name: name, city: \"Rome\" }
}
effect leave() {
  allow anyone
  drop customers[caller]
}
effect leave_for_good() {
  allow anyone
  forget caller
}
effect knock() {
  allow anyone
  let once = Id.new()
  after 0.ms shut() key once else nothing
}
effect shut() {
  allow caller == clock
  reject \"shut\"
}
";

fn personal(bench: &mut Bench) {
    println!("personal");
    let joined = |rows: usize| {
        let mut world = world(with_page("personal", CUSTOMERS, "<p>x</p>"));
        for i in 0..rows {
            call(&mut world, "join", &format!("user{i}"), vec![Value::text(format!("name{i}"))]);
        }
        world
    };
    let sample = |rows: usize, step: &dyn Fn(&mut World, usize, &str)| {
        let mut world = joined(rows);
        median((0..21).map(|i| timed(|| step(&mut world, i, &format!("user{}", rows - 1 - i)))).collect())
    };
    let update =
        |world: &mut World, i: usize, who: &str| call(world, "join", who, vec![Value::text(format!("again{i}"))]);
    let forget = |world: &mut World, _: usize, who: &str| call(world, "leave_for_good", who, Vec::new());
    let again = |world: &mut World, i: usize, who: &str| {
        call(world, "leave", who, Vec::new());
        call(world, "join", who, vec![Value::text(format!("back{i}"))]);
    };
    // A message that is refused and says `else nothing` is marked done by an event that writes no value.
    let knock = |world: &mut World, _: usize, who: &str| call(world, "knock", who, Vec::new());
    for (what, step, limit) in [
        ("commit", &update as &dyn Fn(&mut World, usize, &str), 8.0),
        ("forget", &forget, 12.0),
        ("drop and join", &again, 8.0),
        ("message marked done", &knock, 8.0),
    ] {
        let (early, late) = (sample(400, step), sample(8000, step));
        println!("  {what} with 400 personal rows: {early:.4} ms\n  {what} with 8000 personal rows: {late:.4} ms");
        bench.ratio(&format!("a {what} got slower as the state grew"), late / early.max(0.005), limit);
    }
}

// A folder of its own for a bench's logs, taken away when it ends.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Folder {
        let dir = std::env::temp_dir().join(format!("skelpy-bench-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn disk(bench: &mut Bench) {
    println!("disk");
    let source = "export shared stock = 0
effect restock() {
  allow anyone
  stock <- stock + 1
}
effect look() -> Int {
  allow anyone
  stock
}
";
    let prog = with_page("disk", source, "<p>{app.stock}</p>");
    let folder = Folder::new("disk");
    let path = folder.0.join("bench.sky.log");
    let mut world = World::open(&prog, &path, Ids::Seeded(1)).expect("a store");
    world.logs.echo = false;
    let alone: i32 = 200;
    let waiting = median((0..alone).map(|_| timed(|| call(&mut world, "restock", "anna", Vec::new()))).collect());
    let events = world.log().len();
    let reading = median((0..alone).map(|_| timed(|| call(&mut world, "look", "anna", Vec::new()))).collect());
    let wrote = world.log().len() - events;
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(1)).expect("the store again");
    let kept = again.read("stock").cloned();
    println!("  a commit that waits for its own fsync: {waiting:.4} ms");
    println!("  a call that only reads: {reading:.4} ms, and {wrote} events");
    println!("  the log gives back {kept:?} of {alone} commits");
    if kept != Some(Value::Int(i64::from(alone))) {
        eprintln!("  the log did not give back every commit");
        bench.failed = true;
    }
    if wrote > 0 || reading * 10.0 > waiting {
        eprintln!("  a call that only reads wrote the log, or waited as a commit does");
        bench.failed = true;
    }
}

// A commit of a person's value on disk, when the log holds the keys of few people and of many: what a commit does for
// the keys is of the people it seals for, and not of every person the log has.
fn people(bench: &mut Bench) {
    println!("people");
    let source = "record Note {
  id: Id
  owner: Id
  personal text of owner: Text
}
shared notes: List[Note] = []
effect write(personal text of caller: Text) {
  allow anyone
  let id = Id.new()
  notes[id] <- Note { id: id, owner: caller, text: text }
}
";
    let prog = with_page("people", source, "<p>notes</p>");
    let folder = Folder::new("people");
    let mut each = Vec::new();
    for people in [500, 20000] {
        let path = folder.0.join(format!("people-{people}.sky.log"));
        let mut world = World::open(&prog, &path, Ids::Seeded(1)).expect("a store");
        world.logs.echo = false;
        for person in 0..people {
            call(&mut world, "write", &format!("p{person}"), vec![Value::text("a note")]);
        }
        let ms =
            median((0..200).map(|_| timed(|| call(&mut world, "write", "p0", vec![Value::text("again")]))).collect());
        println!("  a commit of a person's value, the log holding {people} people's keys: {ms:.4} ms");
        each.push(ms);
    }
    bench.ratio("a commit got slower with the people the log holds", each[1] / each[0], 2.0);
}

fn open(bench: &mut Bench) {
    println!("open");
    let source = "record Order {
  id: Id
  owner: Id
  qty: Int
  personal note of owner: Text
}
shared orders: List[Order] = []
export shared total = 0
effect place(qty: Int, personal note of caller: Text) {
  allow anyone
  let id = Id.new()
  orders[id] <- Order { id: id, owner: caller, qty: qty, note: note }
  total <- total + qty
}
";
    let prog = with_page("open", source, "<p>{app.total}</p>");
    let folder = Folder::new("open");
    let mut per_event = Vec::new();
    for events in [8000, 32000] {
        let path = folder.0.join(format!("open-{events}.sky.log"));
        let mut writer = World::open(&prog, &path, Ids::Seeded(1)).expect("a store");
        writer.logs.echo = false;
        let mut total = 0;
        for i in 1..=events {
            let qty = i % 9;
            total += qty;
            call(
                &mut writer,
                "place",
                &format!("p{}", i % 500),
                vec![Value::Int(qty), Value::text(format!("order {i}, left at the door"))],
            );
        }
        // A server that runs long holds in memory the last events, and not every one since it started.
        let held = writer.log().len();
        println!("  after {events} events, {held} held in memory");
        if held > 20_000 {
            eprintln!("  a world on its store held every event in memory");
            bench.failed = true;
        }
        drop(writer);
        let times: Vec<f64> = (0..5)
            .map(|_| {
                let mut opened = None;
                let ms = timed(|| opened = Some(World::open(&prog, &path, Ids::Seeded(1)).expect("the store again")));
                let opened = opened.unwrap();
                if opened.read("total") != Some(&Value::Int(total)) || opened.seq() != events {
                    eprintln!("  a log did not give back what was written");
                    bench.failed = true;
                }
                ms
            })
            .collect();
        let ms = median(times);
        let events = f64::from(u32::try_from(events).unwrap());
        per_event.push(ms / events);
        println!("  {events} events open in {ms:.1} ms, {:.2} µs an event", ms / events * 1000.0);
    }
    bench.ratio("opening a log got worse than linear in its length", per_event[1] / per_event[0], 2.0);
}

fn compute(bench: &mut Bench) {
    println!("compute");
    let source = "record Item {
  id: Id
  n: Int
  group: Int
}
shared items: List[Item] = []
export shared seen = 0
effect add(k: Int) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, n: k, group: k % 10 }
}
effect report(g: Int) -> Int locks items {
  allow anyone
  let total = items.filter(|i| i.group == g).sum(|i| i.n * 2 + i.n % 7)
  let many = items.count(|i| i.n % 3 == 0 and i.group != g)
  let picked = items.filter(|i| i.n % 1000 == g).map(|i| i.n)
  total + many + picked.sum()
}
";
    let prog = with_page("compute", source, "<p>{app.seen}</p>");
    let cost = |rows: i64| {
        let mut world = world(prog.clone());
        for k in 0..rows {
            call(&mut world, "add", "anna", vec![Value::Int(k)]);
        }
        median((0..21).map(|i| timed(|| call(&mut world, "report", "anna", vec![Value::Int(i % 10)]))).collect())
    };
    let (few, many) = (cost(10_000), cost(100_000));
    println!("  a report over 10000 rows: {few:.2} ms\n  a report over 100000 rows: {many:.2} ms");
    // Ten times the rows cost ten times as much, and up to twice that as they outgrow the processor's caches, which
    // differ from one machine to another; a report that read every row for each row would cost a hundred times.
    bench.ratio("a row of a report got dearer as the rows grew", many / few.max(0.05), 40.0);
}

// A report over each kind of number, the same work over the same rows: what a kind costs over an `Int`.
fn numbers(bench: &mut Bench) {
    println!("numbers");
    let source = "record Item {
  id: Id
  n: Int
  f: Float
  d: Decimal
  w: u32
}
shared items: List[Item] = []
effect add(k: Int) {
  allow anyone
  let id = Id.new()
  let tenth = Decimal.of(k).divide(10, 1, \"down\")
  items[id] <- Item { id: id, n: k, f: Float.of(tenth), d: tenth, w: u32.of(k) }
}
effect whole() -> Int locks items { allow anyone  items.fold(0, |acc, i| acc + i.n * 3 - 7) }
effect floats() -> Float locks items { allow anyone  items.fold(0, |acc, i| acc + i.f * 3 - 7) }
effect decimals() -> Decimal locks items { allow anyone  items.fold(0, |acc, i| acc + i.d * 3 - 7) }
effect bits() -> u32 locks items { allow anyone  items.fold(0, |acc, i| acc ^ i.w * 3 + 7) }
effect sines() -> Float locks items { allow anyone  items.fold(0, |acc, i| acc + i.f.sin()) }
export shared seen = 0
";
    let mut world = world(with_page("numbers", source, "<p>{app.seen}</p>"));
    for k in 0..10_000 {
        call(&mut world, "add", "anna", vec![Value::Int(k)]);
    }
    // Each is held to the fold before it that differs from it in one thing alone: a kind to the same work over `Int`, and
    // the sine, which one processor works out in twice the time of another, to a fold of the `Float` it is taken of.
    let kinds = [
        ("floats", "Float", 0, 3.0),
        ("bits", "u32", 0, 3.0),
        ("decimals", "Decimal", 0, 6.0),
        ("sines", "sines", 1, 4.0),
    ];
    let costs = in_turns(kinds.len() + 1, |at| {
        let effect = if at == 0 { "whole" } else { kinds[at - 1].0 };
        asked_by_many(&mut world, effect, &[])
    });
    println!("  a fold of Int over 10000 rows: {:.2} ms", costs[0]);
    for ((_, kind, beside, limit), ms) in kinds.into_iter().zip(&costs[1..]) {
        println!("  a fold of {kind} over 10000 rows: {ms:.2} ms");
        let other = if beside == 0 { "Int" } else { kinds[beside - 1].1 };
        bench.ratio(&format!("a fold of {kind} got dearer beside one of {other}"), ms / costs[beside].max(0.05), limit);
    }
}

// Reports with the kinds of data over the same rows as one of an `Int`: how old each row is, the hour each was made at
// in Rome, a table made of them by a fold, and what a table answers, at 100 and at 3000 keys.
fn data(bench: &mut Bench) {
    println!("data");
    let source = "record Item {
  id: Id
  n: Int
  made: Time
}
shared items: List[Item] = []
shared table: Map[Int, Int] = [:]
effect add(k: Int) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, n: k, made: now - k * 1.min }
}
effect fill(keys: List[(Int, Int)]) { allow anyone  table <- Map.of(keys) }
effect whole() -> Int locks items { allow anyone  items.fold(0, |acc, i| acc + i.n * 3 - 7) }
effect old() -> Duration locks items { allow anyone  items.fold(0.ms, |acc, i| acc + (now - i.made) / 2) }
effect hours() -> Int locks items { allow anyone  items.fold(0, |acc, i| acc + i.made.in_zone(\"Europe/Rome\").hour()) }
effect by_day() -> Map[Date, Int] locks items {
  allow anyone
  items.fold([:], |all, i| all.with(i.made.in_zone(\"Europe/Rome\").date(), i.n))
}
effect grouped() -> Map[Int, Int] locks items { allow anyone  items.fold([:], |all, i| all.with(i.n, i.n)) }
effect asked(keys: List[Int]) -> Int {
  allow anyone
  keys.fold(0, |acc, k| if table[k] is some(n) { acc + n } else { acc })
}
export shared seen = 0
";
    let mut world = world(with_page("data", source, "<p>{app.seen}</p>"));
    for k in 0..10_000 {
        call(&mut world, "add", "anna", vec![Value::Int(k)]);
    }
    let kinds = [
        ("old", "how old each is", 5.0),
        ("hours", "its hour in Rome", 6.0),
        ("by_day", "a map by its day", 10.0),
        ("grouped", "a map of 10000 keys", 20.0),
    ];
    let costs = in_turns(kinds.len() + 1, |at| {
        let effect = if at == 0 { "whole" } else { kinds[at - 1].0 };
        asked_by_many(&mut world, effect, &[])
    });
    let whole = costs[0];
    println!("  a fold of Int over 10000 rows: {whole:.2} ms");
    for ((_, what, limit), ms) in kinds.into_iter().zip(&costs[1..]) {
        println!("  a fold of {what}: {ms:.2} ms");
        bench.ratio(&format!("a fold of {what} got dearer beside one of Int"), ms / whole.max(0.05), limit);
    }
    let keys = Value::List((0..10_000).map(|k| Value::Int(k * 7919 % 100)).collect());
    let sizes = [100, 3_000];
    let costs = in_turns(sizes.len(), |at| {
        let pairs = (0..sizes[at]).map(|k| Value::Tuple([Value::Int(k), Value::Int(k)].into()));
        call(&mut world, "fill", "anna", vec![Value::List(pairs.collect())]);
        asked_by_many(&mut world, "asked", std::slice::from_ref(&keys))
    });
    let (small, large) = (costs[0], costs[1]);
    println!("  10000 questions of a map of 100 keys: {small:.2} ms\n  of one of 3000 keys: {large:.2} ms");
    bench.ratio("a question of a map got dearer with its keys", large / small.max(0.05), 3.0);
}

// What a program works out by itself, over a list it is given and not over rows: lists and maps built by a fold, a pure
// called for each, records made, and a choice made for each. Each is held to a cost that grows with the length of the
// list and not with its square.
fn work(bench: &mut Bench) {
    println!("work");
    let source = "record Item {
  id: Id
  n: Int
  even: Bool
}
export shared seen = 0
pure step(n: Int) -> Int { if n % 2 == 0 { n / 2 } else { n * 3 + 1 } }
pure kind(n: Int) -> Text { if n % 15 == 0 { \"both\" } else { if n % 5 == 0 { \"five\" } else { if n % 3 == 0 { \"three\" } else { \"none\" } } } }
effect appended(xs: List[Int]) -> Int { allow anyone  xs.fold([], |all, x| all + [x * 2]).length() }
effect joined(xs: List[Int]) -> Int { allow anyone  xs.fold([], |all, x| all + [x, x + 1]).length() }
effect counted(xs: List[Int]) -> Int {
  allow anyone
  let by = xs.fold([:], |all, x| all.with(x % 100, if all[x % 100] is some(n) { n + 1 } else { 1 }))
  by.length()
}
effect called(xs: List[Int]) -> Int { allow anyone  xs.fold(0, |all, x| all + step(x)) }
effect made(xs: List[Int]) -> Int { allow anyone  xs.map(|x| Item { id: caller, n: x, even: x % 2 == 0 }).length() }
effect chosen(xs: List[Int]) -> Int { allow anyone  xs.count(|x| kind(x) == \"five\") }
";
    let mut world = world(with_page("work", source, "<p>{app.seen}</p>"));
    for effect in ["appended", "joined", "counted", "called", "made", "chosen"] {
        let lists = [1_000, 8_000].map(|size| Value::List((0..size).map(Value::Int).collect()));
        let costs = in_turns(lists.len(), |at| asked_by_many(&mut world, effect, &lists[at..=at]));
        let (few, many) = (costs[0], costs[1]);
        println!("  {effect}: 1000 in {few:.3} ms, 8000 in {many:.3} ms, {:.0} ns each", many / 8_000.0 * 1e6);
        bench.ratio(&format!("{effect} got dearer for each as the list grew"), many / few.max(0.005) / 8.0, 2.0);
    }
}

const SHOP: &str = "record Product {
  id: Int
  name: Text
  price: Money[eur]
  note: Option[Text]
}
secret shop = postgres(env(\"SKELPY_BENCH_SHOP\"))
export shared visits = 0
effect find(shop: secret, id: Int) -> Option[Product] {
  allow anyone
  shop.one[Product](\"select id, name, price_cents as price, note from bench_products where id = $1\", id)
}
effect visit() {
  allow anyone
  visits <- visits + 1
}
effect sell(shop: secret, id: Int) {
  allow anyone
  visits <- visits + 1
  after 0.ms shop.exec(\"insert into bench_sales (id) values ($1)\", id) key id then sold(id) else unsold(id)
}
effect sold(id: Int) {
  allow caller == clock
  visits <- visits + 1
}
effect unsold(id: Int) {
  allow caller == clock
}
";

// A world of the shop whose database is answered here at once, so what is measured is the runtime's part of a call
// that waits: the call that suspends, the rows read as their record, and the run again.
fn shop() -> World {
    let mut world = world(with_page("query", SHOP, "<p>{app.visits}</p>"));
    world.hold_secret("shop", "postgres://bench@127.0.0.1:9/bench");
    world.ask_off_world();
    world
}

// Every ask of the world answered at once: a read with the one product, a write as done.
fn answer_all(world: &mut World) -> usize {
    use skelpy_runtime::outside::rows::{Cell, Cells};
    use skelpy_runtime::outside::{Answer, Ask, Written};
    let asks = world.take_asks();
    let count = asks.len();
    for (ticket, ask) in asks {
        let answer = match ask {
            Ask::Write { .. } => Answer::Written(Ok(Written::Done)),
            _ => Answer::Rows(
                vec![vec![
                    ("id".into(), Cell::Integer(1)),
                    ("name".into(), Cell::Text("tea".into())),
                    ("price".into(), Cell::Integer(250)),
                    ("note".into(), Cell::Null),
                ]],
                Cells::default(),
            ),
        };
        world.answered(ticket, Ok(answer));
    }
    count
}

fn query(bench: &mut Bench) {
    println!("query");
    let calls = samples();
    let mut world = shop();
    world.session("anna", None);
    let plain = median((0..calls).map(|_| timed(|| call(&mut world, "visit", "anna", Vec::new()))).collect());
    let mut asked = 0;
    let suspended = median(
        (0..calls)
            .map(|n| {
                timed(|| {
                    let id = format!("c{n}");
                    let (outcome, _) = world.window_call("find", "anna", vec![Value::Int(1)], Some(&id));
                    assert_eq!(outcome, skelpy_runtime::world::Outcome::Waiting, "find waits for the database");
                    asked += answer_all(&mut world);
                })
            })
            .collect(),
    );
    assert_eq!(asked, calls, "each call asked the database once");
    let together = timed(|| {
        for n in 0..calls {
            world.window_call("find", "anna", vec![Value::Int(1)], Some(&format!("t{n}")));
        }
        answer_all(&mut world);
    });
    let mut next = 0;
    let writing = median(
        (0..calls)
            .map(|_| {
                next += 1;
                let before = world.seq();
                timed(|| {
                    call(&mut world, "sell", "anna", vec![Value::Int(next)]);
                    while world.seq() < before + 2 {
                        assert!(answer_all(&mut world) > 0, "the write is asked of the database");
                    }
                })
            })
            .collect(),
    );
    // Writes that wait in the outbox, as when a database was down: a pass reads the writes the database can take now,
    // and not the whole queue, so draining n of them grows as n.
    let drain = |n: i64| {
        let mut queue = shop();
        timed(|| {
            for id in 0..n {
                call(&mut queue, "sell", "anna", vec![Value::Int(id)]);
            }
            while queue.seq() < 2 * n {
                answer_all(&mut queue);
            }
        })
    };
    let (small, large) = (drain(500), drain(2000));
    println!("  a call that commits a write: {:.1} µs", plain * 1000.0);
    println!("  500 writes queued at once, sent and recorded: {small:.0} ms; 2000: {large:.0} ms");
    println!(
        "  a call that sends a write to a database, until then records it, the runtime's part: {:.1} µs",
        writing * 1000.0
    );
    println!("  a call that waits for one row, the runtime's part: {:.1} µs", suspended * 1000.0);
    println!("  {calls} such calls at once: {together:.0} ms");
    // Four times the writes take about four times as long; as n² they would take sixteen.
    bench.ratio("a queue of writes drains slower than its length grows", large / small.max(0.5), 8.0);
    // A write records two events, the call that sends it and its `then`, and asks the database between them: its
    // runtime's part is held to six times two calls that write, as the first build's is to six times one call, whose
    // commit alone cost what a write's ask did.
    bench.ratio(
        "a write to a database costs the runtime more than 6 times its two events",
        writing / (2.0 * plain).max(0.0005),
        6.0,
    );
    bench.ratio(
        "a call that waits costs the runtime more than 6 times a call that writes",
        suspended / plain.max(0.0005),
        6.0,
    );
}

const DOMAINS: &str = "record Order {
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
  let total = lines.sum(|l| l.price)
  if orders[order] is some(o) {
    orders[order] <- Order { id: order, total: total }
  }
}
";

// A call in the domain of an order, which adds a line and sums the order's lines, with 10 orders of 10 lines and
// with 2000: it reads the lines of its order through the index of their field, so it costs the same.
fn domains(bench: &mut Bench) {
    println!("domains");
    let measure = |orders: usize| -> f64 {
        let mut world = world(program("domains", &[("app.sky", DOMAINS)]));
        world.session("anna", None);
        let mut ids = Vec::new();
        for n in 0..orders {
            let outcome = world.call("open", "anna", vec![Value::Int(1)], None);
            let skelpy_runtime::world::Outcome::Done(id) = outcome else { panic!("open: {outcome:?}") };
            for _ in 0..9 {
                call(&mut world, "add_line", "anna", vec![id.clone(), Value::Int(i64::try_from(n).unwrap_or(0))]);
            }
            ids.push(id);
        }
        let calls = samples();
        median(
            (0..calls)
                .map(|n| {
                    let id = ids[n % ids.len()].clone();
                    timed(|| call(&mut world, "add_line", "anna", vec![id, Value::Int(1)]))
                })
                .collect(),
        )
    };
    let small = measure(10);
    let large = measure(2000);
    println!("  a call in a domain, 10 orders: {small:.4} ms\n  a call in a domain, 2000 orders: {large:.4} ms");
    bench.ratio("a call in a domain got slower with the other domains' rows", large / small.max(0.005), 4.0);
}

fn main() {
    let only: Vec<String> = std::env::args().skip(1).filter(|arg| !arg.starts_with('-')).collect();
    let mut bench = Bench { failed: false };
    let all: [Named; 19] = [
        ("commit", commit),
        ("fanout", fanout),
        ("table", table),
        ("writes", writes),
        ("found", found),
        ("outbox", outbox),
        ("tenant", tenant),
        ("domains", domains),
        ("mine", mine),
        ("room", room),
        ("personal", personal),
        ("disk", disk),
        ("people", people),
        ("open", open),
        ("compute", compute),
        ("numbers", numbers),
        ("data", data),
        ("work", work),
        ("query", query),
    ];
    for (name, run) in all {
        if only.is_empty() || only.iter().any(|asked| asked == name) {
            run(&mut bench);
        }
    }
    if bench.failed {
        std::process::exit(1);
    }
}
