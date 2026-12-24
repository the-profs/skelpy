//! The bounds a program writes where they apply (docs/design-limits.md, rules 8 and 18), each held at its default and
//! at what a program says: the rows a window holds of a flow, `limit 500`; the bytes an effect's commit writes,
//! `commits 256.kib`; how long a call waits behind another, `waits 5.s`; how long a service is waited for, `waits 1.s`
//! after its secret; the rows a `declassify` counts, `declassify(total, 10)`; the steps a call takes, `steps 50_000_000`,
//! and those of what a window reads; and each bound past its line, refused by the compiler with its kind `bound`. And how
//! large a value may be that a program works out and gives or writes.

use skelpy_core::check::program::Program;
use skelpy_core::errors::CompileError;
use skelpy_core::errors::kinds::kind_of;
use skelpy_core::package::Failure;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{Duration, Instant};

fn resolved(text: &str) -> Result<Program, Failure> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0
}

fn compiled(text: &str) -> Arc<Program> {
    match resolved(text) {
        Ok(prog) => Arc::new(prog),
        Err(Failure::Mistake(err)) => panic!("it compiles: {} ({:?})", err.reason, err.help),
        Err(Failure::Said(said)) => panic!("it compiles: {said}"),
    }
}

// The mistake the compiler finds first in a program.
fn refused(text: &str) -> CompileError {
    match resolved(text) {
        Ok(_) => panic!("it is refused:\n{text}"),
        Err(Failure::Mistake(err)) => err,
        Err(Failure::Said(said)) => panic!("a mistake in the program, not {said}"),
    }
}

fn world_of(prog: Arc<Program>) -> World {
    let mut world = World::new(prog, Ids::Seeded(3));
    world.logs.echo = false;
    world
}

fn last_log(world: &World) -> String {
    world.logs.lines.last().cloned().unwrap_or_default()
}

// A folder of its own, empty.
fn folder(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-bounds-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

// A program of flows over one collection, with the screen that shows them.
const ROWS: &str = "record Item {
  id: Id
  n: Int
}
view Card(Item) {
  allow anyone
  id
  n
}
shared items: List[Item] = []
export flow plain(items) as Card sort n
export flow five_hundred(items) as Card limit 500 sort n
export flow thousand(items) as Card limit 1000 sort n
effect add(n: Int) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, n: n }
}
";

const PAGE: &str = "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <main>
  <p s-for=\"c in app.plain key c.id\">{c.n}</p>
  <p s-for=\"c in app.five_hundred key c.id\">{c.n}</p>
  <p s-for=\"c in app.thousand key c.id\">{c.n}</p>
  </main>
</template>
";

// A program of a file and the view of its screen.
fn with_page(name: &str, text: &str, page: &str) -> Arc<Program> {
    let dir = folder(name);
    std::fs::write(dir.join("sky.json"), r#"{ "name": "app", "version": "0.1.0", "main": "app.sky" }"#).unwrap();
    std::fs::write(dir.join("app.sky"), text).unwrap();
    std::fs::write(dir.join("Page.skyview"), page).unwrap();
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(dir.clone());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles");
    let _ = std::fs::remove_dir_all(&dir);
    Arc::new(prog)
}

// The numbers of the rows a window was sent of a flow.
fn sent(snapshot: &Value, flow: &str) -> Vec<i64> {
    let Some(Value::List(rows)) = snapshot.field("env").and_then(|env| env.field(flow)) else { panic!("{flow}") };
    rows.iter()
        .map(|row| match row.field("n") {
            Some(Value::Int(n)) => *n,
            other => panic!("n: {other:?}"),
        })
        .collect()
}

#[test]
fn a_flow_with_no_limit_sends_a_hundred_rows_and_one_with_a_limit_sends_as_many_as_it_says() {
    let prog = with_page("rows", ROWS, PAGE);
    let flow = |name: &str| prog.flows.get(name).map(|at| prog.item(*at)).expect("a flow");
    assert!(matches!(&flow("plain").kind, skelpy_core::syntax::ast::ItemKind::Flow(f) if f.rows() == 100));
    let mut world = world_of(prog.clone());
    world.session("anna", None);
    for n in 0..600 {
        assert!(world.call("add", "anna", vec![Value::Int(n)], None).ok(), "add {n}");
    }
    let snapshot = world.snapshot("anna", true).expect("a snapshot");
    assert_eq!(sent(&snapshot, "plain"), (0..100).collect::<Vec<_>>(), "a hundred rows, the first in its order");
    assert_eq!(sent(&snapshot, "five_hundred"), (0..500).collect::<Vec<_>>(), "500 of 600 rows");
    assert_eq!(sent(&snapshot, "thousand"), (0..600).collect::<Vec<_>>(), "every row, fewer than its limit");
}

// A program whose effects double a text: by default, and saying how much they commit.
const DOUBLES: &str = "shared note = \"\"
effect seed(text: Text) {
  allow anyone
  note <- text
}
effect double() {
  allow anyone
  note <- note + note
}
effect double_256() commits 256.kib {
  allow anyone
  note <- note + note
}
effect double_mib() commits 1.mib {
  allow anyone
  note <- note + note
}
";

fn note_len(world: &World) -> usize {
    match world.read("note") {
        Some(Value::Text(text)) => text.len(),
        other => panic!("note: {other:?}"),
    }
}

#[test]
fn a_commit_over_what_its_effect_says_is_refused_and_changes_nothing() {
    let mut world = world_of(compiled(DOUBLES));
    world.session("anna", None);
    assert!(world.call("seed", "anna", vec![Value::text("x".repeat(40_000))], None).ok());
    // 80 000 bytes are over 64 KiB, which an effect that says nothing commits at most.
    let before = world.seq();
    assert_eq!(world.call("double", "anna", Vec::new(), None), Outcome::Failed("unavailable".into()));
    assert_eq!((world.seq(), note_len(&world)), (before, 40_000), "nothing is written");
    let said = last_log(&world);
    assert!(said.starts_with("patch is ") && said.ends_with(" bytes, above 65536, as double commits"), "{said}");
    // An effect that says 256.kib commits them, and twice that, and not four times.
    assert!(world.call("double_256", "anna", Vec::new(), None).ok());
    assert!(world.call("double_256", "anna", Vec::new(), None).ok());
    assert_eq!(note_len(&world), 160_000);
    let before = world.seq();
    assert_eq!(world.call("double_256", "anna", Vec::new(), None), Outcome::Failed("unavailable".into()));
    assert_eq!((world.seq(), note_len(&world)), (before, 160_000));
    assert!(last_log(&world).ends_with("above 262144, as double_256 commits"), "{}", last_log(&world));
    // One that says 1.mib commits 640 000 bytes, and still refuses 1 280 000.
    assert!(world.call("double_mib", "anna", Vec::new(), None).ok());
    assert!(world.call("double_mib", "anna", Vec::new(), None).ok());
    assert_eq!(note_len(&world), 640_000);
    let before = world.seq();
    assert_eq!(world.call("double_mib", "anna", Vec::new(), None), Outcome::Failed("unavailable".into()));
    assert_eq!((world.seq(), note_len(&world)), (before, 640_000));
    assert!(last_log(&world).ends_with("above 1048576, as double_mib commits"), "{}", last_log(&world));
}

// A program whose two effects take the same value: one waits as long as the language says, and one five seconds.
const WAITS: &str = "shared count = 0
effect add() {
  allow anyone
  count <- count + 1
}
effect add_patiently() waits 5.s {
  allow anyone
  count <- count + 1
}
";

// The clock of the world of the test of waits, which only that test moves.
static WAITS_CLOCK: AtomicI64 = AtomicI64::new(1_700_000_000_000);

fn waits_now() -> i64 {
    WAITS_CLOCK.load(Ordering::Relaxed)
}

// The clock moved on, and what falls due run: the windows each call that ended while it waited was answered.
fn moved(world: &mut World, ms: i64) -> Vec<(String, Outcome)> {
    WAITS_CLOCK.fetch_add(ms, Ordering::Relaxed);
    world.tick().expect("the clock moves");
    world.take_woken().into_iter().map(|woken| (woken.id, woken.outcome)).collect()
}

// A world where Anna's call holds `count` until its answer is sent, and Bruno's call of an effect waits behind it.
fn waiting_behind(effect: &str) -> (World, skelpy_runtime::world::Kept) {
    let mut world = world_of(compiled(WAITS));
    world.start_clock(waits_now);
    // The clock moves past the world's last time, so Anna's call is stamped now, and Bruno's waits from now.
    WAITS_CLOCK.fetch_add(1000, Ordering::Relaxed);
    world.session("anna", None);
    world.session("bruno", None);
    let (first, kept) = world.window_call("add", "anna", Vec::new(), Some("a1"));
    assert!(first.ok());
    let (second, _) = world.window_call(effect, "bruno", Vec::new(), Some("b1"));
    assert_eq!(second, Outcome::Waiting);
    (world, kept)
}

#[test]
fn a_call_waits_a_second_behind_another_and_five_when_its_effect_says_waits_five_seconds() {
    let busy = || vec![("b1".to_string(), Outcome::Failed("busy".into()))];
    // By default, a second: not refused at it, and refused just after.
    let (mut world, _kept) = waiting_behind("add");
    assert_eq!(moved(&mut world, 1000), Vec::new());
    assert_eq!(moved(&mut world, 1), busy());
    // An effect that says five seconds waits past one, and past four.
    let (mut world, _kept) = waiting_behind("add_patiently");
    let ends = world.next_due().expect("the end of the wait") - skelpy_runtime::world::serve::wall_clock();
    assert!((4000..=5001).contains(&ends), "the clock wakes when the wait ends, in {ends} ms");
    assert_eq!(moved(&mut world, 1001), Vec::new());
    assert_eq!(moved(&mut world, 3999), Vec::new());
    assert_eq!(moved(&mut world, 1), busy());
    assert_eq!(world.read("count"), Some(&Value::Int(1)), "only Anna's call ran");
    // And when what it waits for is given back within the five seconds, it runs.
    let (mut world, kept) = waiting_behind("add_patiently");
    assert_eq!(moved(&mut world, 3000), Vec::new());
    world.unlock(kept);
    let woken: Vec<(String, Outcome)> = world.take_woken().into_iter().map(|woken| (woken.id, woken.outcome)).collect();
    assert_eq!(woken, vec![("b1".to_string(), Outcome::Done(Value::None))]);
    assert_eq!(world.read("count"), Some(&Value::Int(2)));
}

// A program that publishes the total of a personal field, counting ten rows and, at another place, five.
const TOTALS: &str = "record Customer {
  id: Id
  personal spent of id: Int
}
shared customers: List[Customer] = []
shared total = 0
effect add(personal spent of caller: Int) {
  allow anyone
  customers[caller] <- Customer { id: caller, spent: spent }
}
effect publish_ten() locks customers {
  allow anyone
  total <- declassify(sum(customers, 0) { c in c.spent }, 10)
}
effect publish() locks customers {
  allow anyone
  total <- declassify(sum(customers, 0) { c in c.spent })
}
";

// A person of the program, by a number, adds what they spent.
fn spends(world: &mut World, who: u8, spent: i64) {
    let caller = Value::Id([who; 16]);
    assert!(world.call("add", "anna", vec![Value::Int(spent)], Some(caller)).ok(), "add of {who}");
}

fn too_few() -> Outcome {
    Outcome::Failed("too_few".into())
}

#[test]
fn a_declassify_counts_the_rows_it_says_and_a_new_release_differs_by_as_many() {
    let mut world = world_of(compiled(TOTALS));
    world.session("anna", None);
    for who in 1..=9 {
        spends(&mut world, who, 10);
    }
    // A row whose value is zero is not counted.
    spends(&mut world, 100, 0);
    assert_eq!(world.call("publish_ten", "anna", Vec::new(), None), too_few(), "nine rows counted");
    assert_eq!(world.read("total"), Some(&Value::Int(0)));
    spends(&mut world, 10, 10);
    assert!(world.call("publish_ten", "anna", Vec::new(), None).ok(), "ten rows counted");
    assert_eq!(world.read("total"), Some(&Value::Int(100)));
    // A minute later, nine rows more differ from the first release by nine, and ten by ten.
    world.advance(60_000).expect("the clock moves");
    for who in 11..=19 {
        spends(&mut world, who, 10);
    }
    assert_eq!(world.call("publish_ten", "anna", Vec::new(), None), too_few(), "nine rows differ");
    assert_eq!(world.read("total"), Some(&Value::Int(100)));
    spends(&mut world, 20, 10);
    assert!(world.call("publish_ten", "anna", Vec::new(), None).ok(), "ten rows differ");
    assert_eq!(world.read("total"), Some(&Value::Int(200)));
}

#[test]
fn a_declassify_that_says_no_number_counts_five_rows() {
    let mut world = world_of(compiled(TOTALS));
    world.session("anna", None);
    for who in 1..=4 {
        spends(&mut world, who, 3);
    }
    assert_eq!(world.call("publish", "anna", Vec::new(), None), too_few(), "four rows counted");
    spends(&mut world, 5, 3);
    assert!(world.call("publish", "anna", Vec::new(), None).ok(), "five rows counted");
    assert_eq!(world.read("total"), Some(&Value::Int(15)));
    // A minute later, four rows more are too few a difference, and five are not.
    world.advance(60_000).expect("the clock moves");
    for who in 6..=9 {
        spends(&mut world, who, 3);
    }
    assert_eq!(world.call("publish", "anna", Vec::new(), None), too_few(), "four rows differ");
    spends(&mut world, 10, 3);
    assert!(world.call("publish", "anna", Vec::new(), None).ok(), "five rows differ");
    assert_eq!(world.read("total"), Some(&Value::Int(30)));
}

// A server on this machine that answers each request it is sent, after a while, with the same text.
fn slow_server(after: Duration, requests: usize) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for _ in 0..requests {
            let Ok((stream, _)) = listener.accept() else { return };
            std::thread::spawn(move || {
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                // The request is read to the end of its headers; a GET sends no body.
                loop {
                    let mut line = String::new();
                    if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim_end().is_empty() {
                        break;
                    }
                }
                std::thread::sleep(after);
                let mut stream = stream;
                let body = "late but here";
                let head = format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(body.as_bytes());
            });
        }
    });
    address
}

// A program that asks the service at an address, its secret saying how long it is waited for, or not. The key is
// `PATH`, which every system sets; the server here takes any.
fn service(address: &str, waits: &str) -> Arc<Program> {
    compiled(&format!(
        "secret crm = http(\"{address}\", env(\"PATH\")) keeps nothing{waits}
effect status() -> Text {{
  allow anyone
  crm.get(\"/status\")
}}
"
    ))
}

// How long a program waits for its one secret, as the compiler read it.
fn secret_wait(prog: &Program) -> i64 {
    let [at] = prog.secrets.as_slice() else { panic!("one secret") };
    let skelpy_core::syntax::ast::ItemKind::Secret(secret) = &prog.item(*at).kind else { panic!("a secret") };
    secret.wait_ms()
}

#[test]
fn a_service_whose_secret_waits_a_second_is_not_waited_for_two() {
    assert_eq!(secret_wait(&service("https://crm.example.com", " waits 1.s")), 1000);
    let mut world = world_of(service(&slow_server(Duration::from_secs(2), 1), " waits 1.s"));
    let start = Instant::now();
    assert_eq!(world.call("status", "anna", Vec::new(), None), Outcome::Failed("unavailable".into()));
    let took = start.elapsed();
    // Not asked again: a system that was late is not waited for twice.
    assert!(took >= Duration::from_millis(900) && took < Duration::from_millis(1900), "it took {took:?}");
    assert!(last_log(&world).starts_with("crm: "), "{}", last_log(&world));
}

#[test]
fn a_service_whose_secret_says_nothing_is_waited_for_ten_seconds() {
    assert_eq!(secret_wait(&service("https://crm.example.com", "")), 10_000);
    let mut world = world_of(service(&slow_server(Duration::from_secs(2), 1), ""));
    assert_eq!(world.call("status", "anna", Vec::new(), None), Outcome::Done(Value::text("late but here")));
}

// What each program that crosses a bound is refused with, and that its kind is `bound`.
#[test]
fn a_bound_past_its_line_does_not_compile_and_its_kind_is_bound() {
    let flow = |limit: &str| {
        format!(
            "record Item {{\n  id: Id\n  n: Int\n}}\nview Card(Item) {{\n  allow anyone\n  id\n  n\n}}\nshared items: List[Item] = []\nexport flow all(items) as Card {limit}\n"
        )
    };
    let effect = |clauses: &str| {
        format!("shared count = 0\neffect add(){clauses} {{\n  allow anyone\n  count <- count + 1\n}}\n")
    };
    let secret = |kind: &str| format!("secret crm = {kind} keeps nothing");
    let service = secret("http(\"https://crm.example.com\", env(\"CRM_TOKEN\"))");
    let model = secret("model(\"memory://crm\")");
    let cases: Vec<(String, &str)> = vec![
        (flow("limit 0"), "limit 0 of a flow is from 1 to 1000, as many rows as a window holds at once"),
        (flow("limit 1001"), "limit 1001 of a flow is from 1 to 1000, as many rows as a window holds at once"),
        (
            effect(" commits 2.mib"),
            "effect add commits from 1.kib to 1.mib, as one commit is one event sent to every window it reaches",
        ),
        (
            effect(" commits 0.kib"),
            "effect add commits from 1.kib to 1.mib, as one commit is one event sent to every window it reaches",
        ),
        (
            effect(" waits 11.s"),
            "a call of effect add waits from 1.ms to 10.s, as a call that waits holds its caller's window",
        ),
        (
            effect(" waits 0.ms"),
            "a call of effect add waits from 1.ms to 10.s, as a call that waits holds its caller's window",
        ),
        (
            format!("{model} waits 6.min\n"),
            "secret crm waits for its model from 1.ms to 5.min, as a call that waits holds its caller's window",
        ),
        (
            format!("{service} waits 61.s\n"),
            "secret crm waits for its service from 1.ms to 1.min, as a call that waits holds its caller's window",
        ),
        (
            TOTALS.replace("c.spent }, 10)", "c.spent }, 2)"),
            "a declassify counts 3 rows at least, as fewer can be read back to one of them",
        ),
        (effect(" commits 64.kib waits 2.s commits 128.kib"), "an effect says once how much it commits"),
        (effect(" waits 2.s commits 64.kib waits 3.s"), "an effect says once how long a call of it waits"),
    ];
    for (source, reason) in &cases {
        let err = refused(source);
        assert_eq!(err.reason, *reason, "{source}");
        assert_eq!(kind_of(&err.reason), Some("bound"), "{reason}");
    }
    // At the lines, and in any order, each compiles.
    for source in [
        flow("limit 1"),
        flow("limit 1000"),
        effect(" waits 10.s commits 1.kib"),
        effect(" commits 1.mib waits 1.ms"),
        format!("{model} waits 5.min\n"),
        format!("{service} waits 60.s\n"),
        TOTALS.replace("c.spent }, 10)", "c.spent }, 3)"),
    ] {
        compiled(&source);
    }
}

// One effect holds `count`, another `other`: a call of the second gives back what it held while a call of the first
// waits, which runs the waiting call again.
const WAITS_AND_OTHER: &str = "shared count = 0
shared other = 0
effect add() {
  allow anyone
  count <- count + 1
}
effect bump() {
  allow anyone
  other <- other + 1
}
";

// The clock of the test of a wait that goes on through calls run meanwhile, which only that test moves.
static AGAIN_CLOCK: AtomicI64 = AtomicI64::new(1_700_000_000_000);

fn again_now() -> i64 {
    AGAIN_CLOCK.load(Ordering::Relaxed)
}

// Rule 18: a call is refused as long after it began to wait as its effect says, a second here, whatever else runs
// meanwhile. A call that gives back what it held runs the waiting call again, which waits again: its wait goes on from
// when it began, and does not start again.
#[test]
fn a_call_that_waits_is_refused_a_second_after_it_began_to_wait_whatever_else_runs_meanwhile() {
    let mut world = world_of(compiled(WAITS_AND_OTHER));
    world.start_clock(again_now);
    AGAIN_CLOCK.fetch_add(1000, Ordering::Relaxed);
    let moved = |world: &mut World, ms: i64| {
        AGAIN_CLOCK.fetch_add(ms, Ordering::Relaxed);
        world.tick().expect("the clock moves");
        world.take_woken().into_iter().map(|woken| (woken.id, woken.outcome)).collect::<Vec<_>>()
    };
    for who in ["anna", "bruno", "carla"] {
        world.session(who, None);
    }
    let (first, _kept) = world.window_call("add", "anna", Vec::new(), Some("a1"));
    assert!(first.ok());
    let (second, _) = world.window_call("add", "bruno", Vec::new(), Some("b1"));
    assert_eq!(second, Outcome::Waiting);
    assert_eq!(moved(&mut world, 900), Vec::new());
    // Carla's call gives back `other`: Bruno's call is run again, and waits again behind Anna's.
    assert!(world.call("bump", "carla", Vec::new(), None).ok());
    assert_eq!(world.take_woken().len(), 0);
    assert_eq!(world.next_due().map(|due| due - skelpy_runtime::world::serve::wall_clock() <= 1001), Some(true));
    assert_eq!(moved(&mut world, 100), Vec::new(), "at 1000 ms it has waited a second, and no more");
    assert_eq!(moved(&mut world, 1), vec![("b1".to_string(), Outcome::Failed("busy".into()))]);
    assert_eq!(world.read("count"), Some(&Value::Int(1)), "only Anna's call ran");
}

// Rule 8: a new release only when as many rows differ from each before it as the declassify says, five here. A row is
// known by its key: two people who change what they spent and one who comes are three rows that differ, once each, and
// not five, a row that changed counted as one gone and one come.
#[test]
fn a_release_that_differs_from_the_last_by_two_rows_changed_and_one_come_differs_by_three() {
    let mut world = world_of(compiled(TOTALS));
    world.session("anna", None);
    for who in 1..=5 {
        spends(&mut world, who, 10);
    }
    assert!(world.call("publish", "anna", Vec::new(), None).ok(), "five rows counted");
    assert_eq!(world.read("total"), Some(&Value::Int(50)));
    world.advance(60_000).expect("the clock moves");
    spends(&mut world, 1, 17);
    spends(&mut world, 2, 30);
    spends(&mut world, 6, 4);
    assert_eq!(world.call("publish", "anna", Vec::new(), None), too_few(), "three rows differ");
    assert_eq!(world.read("total"), Some(&Value::Int(50)));
    // Two more that change are five rows that differ.
    spends(&mut world, 3, 11);
    spends(&mut world, 4, 12);
    assert!(world.call("publish", "anna", Vec::new(), None).ok(), "five rows differ");
    assert_eq!(world.read("total"), Some(&Value::Int(17 + 30 + 11 + 12 + 10 + 4)));
}

// A release is spaced a minute from the last one that committed: one counted by a call that then did not commit holds
// nothing back.
#[test]
fn a_release_of_a_call_that_did_not_commit_does_not_hold_back_the_next() {
    let program = format!(
        "{TOTALS}effect publish_and_refuse() locks customers {{\n  allow anyone\n  total <- declassify(sum(customers, 0) {{ c in c.spent }})\n  reject \"not now\"\n}}\n"
    );
    let mut world = world_of(compiled(&program));
    world.session("anna", None);
    for who in 1..=5 {
        spends(&mut world, who, 10);
    }
    assert_eq!(world.call("publish_and_refuse", "anna", Vec::new(), None), Outcome::Rejected("not now".into()));
    assert!(world.call("publish", "anna", Vec::new(), None).ok(), "the release refused let nothing out");
    assert_eq!(world.read("total"), Some(&Value::Int(50)));
    // The one that committed holds the next a minute.
    for who in 6..=10 {
        spends(&mut world, who, 10);
    }
    assert_eq!(world.call("publish", "anna", Vec::new(), None), Outcome::Failed("quota".into()));
    world.advance(60_000).expect("the clock moves");
    assert!(world.call("publish", "anna", Vec::new(), None).ok());
}

// The bounds no program sets are in step with those it sets: a call that writes all its effect may commit is one a
// caller can make, within its quota of bytes, and one a window and a gate can send.
#[test]
fn a_call_that_writes_all_its_effect_may_commit_is_within_what_a_caller_and_a_window_may_send() {
    let program = "shared note = \"\"\neffect store(text: Text) commits 1.mib {\n  allow anyone\n  note <- text\n}\n";
    let mut world = world_of(compiled(program));
    world.session("anna", None);
    let text = "x".repeat(1_000_000);
    let outcome = world.call("store", "anna", vec![Value::text(text)], None);
    assert!(outcome.ok(), "{outcome:?}: {}", last_log(&world));
}

// Every bound out of its range in an item is said, each at its number, with the edit `check --fix` makes there; and a
// declassify of more rows than any collection holds is refused, as it would never let its total out.
#[test]
fn every_bound_past_its_line_is_said_at_its_number_with_the_edit_that_mends_it() {
    use skelpy_core::errors::Replace;
    let edits = |err: &CompileError| -> Vec<(u32, u32, String, String)> {
        let all = if err.all.is_empty() { vec![err.clone()] } else { err.all.clone() };
        all.iter()
            .flat_map(|one| one.replace.iter())
            .map(|replace| match replace {
                Replace::Text { span, old, text, .. } => (span.line, span.col, old.clone(), text.clone()),
                Replace::Line(_) => panic!("an edit of the number"),
            })
            .collect()
    };
    let effect = "shared count = 0\neffect add() commits 2.mib waits 11.s steps 200_000_000 {\n  allow anyone\n  count <- count + 1\n}\n";
    assert_eq!(
        edits(&refused(effect)),
        vec![
            (2, 22, "2.mib".into(), "1.mib".into()),
            (2, 34, "11.s".into(), "10.s".into()),
            (2, 45, "200_000_000".into(), "100_000_000".into())
        ]
    );
    let flow = "record Item {\n  id: Id\n}\nview Card(Item) {\n  allow anyone\n  id\n}\nshared items: List[Item] = []\nexport flow all(items) as Card limit 1001\n";
    assert_eq!(edits(&refused(flow)), vec![(9, 38, "1001".into(), "1000".into())]);
    let two = TOTALS.replace(
        "c.spent }, 10)\n",
        "c.spent }, 2)\n  total <- declassify(sum(customers, 0) { c in c.spent }, 2000000)\n",
    );
    let err = refused(&two);
    assert_eq!(err.all.len(), 2, "{err:?}");
    assert_eq!(kind_of(&err.all[1].reason), Some("bound"), "{}", err.all[1].reason);
    let mended: Vec<String> = edits(&err).into_iter().map(|(_, _, old, text)| format!("{old}->{text}")).collect();
    assert_eq!(mended, vec!["2->3", "2000000->1000000"]);
}

// A pure that takes about as many steps as it is told to.
const WORK: &str = "shared count = 0
pure work(n: Int) -> Int {
  var done = 0
  while done < n { done = done + 1 }
  done
}
";

#[test]
fn a_call_takes_no_more_steps_than_its_effect_says_and_one_past_them_changes_nothing() {
    let prog = compiled(&format!(
        "{WORK}effect few(n: Int) steps 1_000 {{
  allow anyone
  count <- work(n)
}}
effect asked(n: Int) steps 1_000 {{
  allow work(n) == n
  count <- count + 1
}}
effect lines(n: Int) steps 1_000 {{
  allow anyone
  count <- work(n)
  count <- count + work(n)
}}
effect calls(n: Int) steps 1_000 {{
  allow anyone
  few(n)
  few(n)
}}
effect plain(n: Int) {{
  allow anyone
  count <- work(n)
}}
effect many(n: Int) steps 20_000_000 {{
  allow anyone
  count <- work(n)
}}
"
    ));
    let mut world = world_of(prog);
    let mut call = |name: &str, n: i64| {
        let before = (world.seq(), world.read("count").cloned());
        let outcome = world.call(name, "anna", vec![Value::Int(n)], None);
        if !outcome.ok() {
            assert_eq!(outcome, Outcome::Failed("unavailable".into()), "{name}({n})");
            assert_eq!((world.seq(), world.read("count").cloned()), before, "{name}({n}) changes nothing");
        }
        (outcome.ok(), last_log(&world))
    };
    for name in ["few", "asked", "lines", "calls"] {
        // Each line, and each effect it calls, takes from the same steps.
        assert!(call(name, 450).0, "{name}");
        let (done, said) = call(name, 1_100);
        assert!(
            !done && said.starts_with(&format!("{name} took the 1_000 steps a call of it takes")),
            "{name}: {said}"
        );
    }
    assert!(call("few", 900).0 && !call("lines", 900).0 && !call("calls", 900).0);
    // Ten million when it says none, and as many as it says.
    assert!(call("plain", 9_000_000).0 && !call("plain", 11_000_000).0);
    assert!(call("many", 11_000_000).0 && !call("many", 21_000_000).0);
}

#[test]
fn a_test_and_the_start_of_a_shared_say_that_they_take_more_steps_than_they_may() {
    let said = refused(&format!("{WORK}shared start = work(20_000_000)\n"));
    assert_eq!(said.reason, "the start of start stops: it takes more than 10_000_000 steps");
}

// What a call leaves of its steps is nothing to the windows it tells: each flow has its own, which its rows share. And a
// condition of a flow may name what it goes over.
#[test]
fn each_flow_a_window_reads_has_steps_of_its_own_which_its_rows_share() {
    let prog = with_page(
        "steps",
        &format!(
            "{WORK}record Item {{
  id: Id
  n: Int
  tags: List[Int]
}}
view Card(Item) {{
  allow anyone
  id
  n
  tags
}}
shared items: List[Item] = []
export flow worked(items) as Card where work(n) >= 0 sort n
export flow again(items) as Card where work(n) >= 0 and tags.any(|tag| tag > 2) and count(tags) {{ tag in tag > 1 }} == 2 sort n
effect add(n: Int) steps 1_000 {{
  allow anyone
  let id = Id.new()
  items[id] <- Item {{ id: id, n: n + work(990) - 990, tags: [1, 2, n] }}
}}
"
        ),
        "<skelpy setup screen home>
  import app
</skelpy>

<template>
  <main>
  <p s-for=\"c in app.worked key c.id\">{c.n}</p>
  <p s-for=\"c in app.again key c.id\">{c.n}</p>
  </main>
</template>
",
    );
    let mut world = world_of(prog);
    world.session("anna", None);
    for n in [1, 4_000_000, 3_000_000] {
        let outcome = world.call("add", "anna", vec![Value::Int(n)], None);
        assert!(outcome.ok(), "{outcome:?}: {}", last_log(&world));
    }
    let snapshot = world.snapshot("anna", true).expect("a snapshot");
    assert_eq!(sent(&snapshot, "worked"), vec![1, 3_000_000, 4_000_000]);
    assert_eq!(sent(&snapshot, "again"), vec![3_000_000, 4_000_000]);
    assert!(world.call("add", "anna", vec![Value::Int(3_500_000)], None).ok());
    let why = world.snapshot("anna", true).expect_err("ten million steps are not enough for the four");
    assert_eq!(why.said(), "it takes more than 10_000_000 steps");
}

// What a program works out may hold one value many times over, and be larger than any machine: it is refused by what it
// would take to write, and not once it is written.
#[test]
fn a_value_that_holds_itself_over_and_over_is_neither_written_nor_given() {
    let prog = compiled(
        "record Node {
  id: Id
  left: Option[Node]
  right: Option[Node]
}
shared root: Option[Node] = none
shared grid: List[List[Int]] = []
pure tree(id: Id, deep: Int) -> Option[Node] {
  var node: Option[Node] = none
  for i in 0..deep { node = some(Node { id: id, left: node, right: node }) }
  node
}
pure square(n: Int) -> List[List[Int]] {
  let row = 0..n
  map(row) { i in row }
}
effect keep_tree(deep: Int) {
  allow anyone
  root <- tree(Id.new(), deep)
}
effect give_tree(deep: Int) {
  allow anyone
  tree(Id.new(), deep)
}
effect send_tree(deep: Int) {
  allow anyone
  after 1.min take_tree(tree(Id.new(), deep))
}
effect take_tree(node: Option[Node]) {
  allow caller == clock
  root <- node
}
effect keep_square(n: Int) locks grid {
  allow anyone
  grid <- square(n)
}
effect give_square(n: Int) {
  allow anyone
  square(n)
}
",
    );
    let mut world = world_of(prog);
    let began = Instant::now();
    for (name, small, large) in [
        ("keep_tree", 5, 60),
        ("give_tree", 5, 60),
        ("send_tree", 5, 60),
        ("keep_square", 50, 90_000),
        ("give_square", 50, 90_000),
    ] {
        assert!(world.call(name, "anna", vec![Value::Int(small)], None).ok(), "{name}: {}", last_log(&world));
        let before = world.seq();
        assert_eq!(
            world.call(name, "anna", vec![Value::Int(large)], None),
            Outcome::Failed("unavailable".into()),
            "{name}"
        );
        assert!(last_log(&world).contains("above 16777216 bytes"), "{name}: {}", last_log(&world));
        assert_eq!(world.seq(), before, "{name}");
    }
    assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
}
