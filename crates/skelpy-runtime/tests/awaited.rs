//! What a simulated server asks of other systems (docs/design/tests.md): an answer comes late, and what commits before
//! it is met; a server that stops meanwhile never hears it, and asks again, or the caller does; a write to a database
//! is done once however often it is sent; and the same seed meets the same.

use skelpy_core::check::program::Program;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Broken, Ids, Simulated, Tests};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let tree = DiskTree::new(std::env::temp_dir());
    let read = resolve_program(&read_source(text), &tree, "app.sky", false).0;
    Arc::new(read.unwrap_or_else(|mistake| panic!("{mistake:?}")))
}

// The runs of each test, on one server and on three nodes.
fn runs(prog: &Arc<Program>, runs: u32) -> [Vec<Simulated>; 2] {
    let tests = Tests::of(prog);
    assert_eq!(tests.run(Ids::Seeded(1), None).failed, [], "as they are run");
    [tests.simulate(runs, 1), tests.simulate_cluster(runs, 1, 3).expect("it is placed")]
}

// Each test holds, as it is run and with what a server and a cluster meet.
fn holds(text: &str, seeds: u32) {
    for run in runs(&compiled(text), seeds).into_iter().flatten() {
        if let Some(Broken { seed, stopped, trace }) = run.broken {
            panic!("{}, seed {seed}: {}, {:?}\n{}", run.test, stopped.why, stopped.found, trace.join("\n"));
        }
    }
}

// The steps of each seed of a test whose last line never holds, on one server and on three nodes.
fn steps(text: &str, seeds: u32) -> [Vec<Vec<String>>; 2] {
    let prog = compiled(text);
    let tests = Tests::of(&prog);
    let trace = |run: Vec<Simulated>| run.into_iter().find_map(|run| run.broken).expect("it never holds").trace;
    [
        (1..=seeds).map(|seed| trace(tests.simulate(1, seed))).collect(),
        (1..=seeds).map(|seed| trace(tests.simulate_cluster(1, seed, 3).expect("it is placed"))).collect(),
    ]
}

const SHOP: &str = r#"
secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing

record Game {
  id: Id
  copies: Int
  sold: Int
}

shared games: List[Game] = []

effect stock(copies: Int) -> Id locks games {
  allow caller == operator
  let id = Id.new()
  games <- games + [Game { id: id, copies: copies, sold: 0 }]
  id
}

effect show(id: Id) {
  allow caller == operator
  after 0.ms display(id) key id else nothing
}

effect display(id: Id) locks games {
  allow caller == clock
  let some(game) = games[id] else { reject "no such game" }
  if game.copies < 1 { reject "none left" }
  games[id].copies <- game.copies - 1
}

effect buy(bank: secret, id: Id) locks games {
  allow anyone
  let some(game) = games[id] else { reject "no such game" }
  if game.copies < 1 { reject "sold out" }
  let said = bank.post("/charges", 40)
  if said != "taken" { reject "not paid" }
  games[id].copies <- game.copies - 1
  games[id].sold <- game.sold + 1
}
"#;

// The copy a call saw before it asked is gone when the answer comes: the call that went through as the test is run is
// refused after it paid, which only an answer that is late shows.
#[test]
fn what_commits_before_an_answer_is_met() {
    let text = format!(
        "{SHOP}
test \"the last copy\" {{
  bank.post(\"/charges\", _) -> \"taken\"
  let go = stock(1) as operator
  show(go) as operator
  buy(go) as anna
}}
"
    );
    // The message of `show` is delivered at once as the test is run, and the copy is sold out before anything is paid.
    let prog = compiled(&text);
    for run in [Tests::of(&prog).simulate(300, 1), Tests::of(&prog).simulate_cluster(300, 1, 3).expect("it is placed")]
    {
        assert!(run[0].broken.is_some(), "no seed sells the last copy");
    }
    let refused_after = |trace: &[String]| {
        let place = |said: &str| trace.iter().position(|step| step.contains(said));
        let (asks, shown) = (place("buy as anna asks bank"), place("deliver display"));
        asks.is_some() && asks < shown
    };
    let broken = (1..300).filter_map(|seed| Tests::of(&prog).simulate(1, seed).remove(0).broken);
    let late: Vec<Broken> = broken.filter(|broken| refused_after(&broken.trace)).collect();
    assert!(!late.is_empty(), "no seed displays the last copy while the bank is asked");
    assert!(
        late.iter().all(|broken| broken.stopped.why == r#"buy was refused: reject "sold out""#),
        "{:?}",
        late[0].stopped
    );
}

// What a server meets while it waits: each of these comes in some seed, and one that stopped is asked again.
#[test]
fn a_server_that_waits_meets_what_one_does() {
    let text = format!(
        "{SHOP}
test \"it is bought\" {{
  bank.post(\"/charges\", _) -> \"taken\"
  let go = stock(5) as operator
  show(go) as operator
  buy(go) as anna
  buy(go) as bruno
  expect games[go].sold == 2
  expect games[go].copies == 2
}}

test \"it is said\" {{
  bank.post(\"/charges\", _) -> \"taken\"
  let go = stock(5) as operator
  show(go) as operator
  buy(go) as anna
  expect games[go].sold == 99
}}
"
    );
    let prog = compiled(text.split("test \"it is said\"").next().expect("the first"));
    for run in runs(&prog, 300).into_iter().flatten() {
        assert!(run.broken.is_none(), "{:?}", run.broken);
    }
    let first = text.find("test \"it is bought\"").expect("the first");
    let second = text.find("test \"it is said\"").expect("the second");
    for traces in steps(&format!("{}{}", &text[..first], &text[second..]), 200) {
        for step in [
            "buy as anna asks bank",
            "bank answers buy as anna",
            "bank did what buy as anna asked, and is not heard",
            "what buy as anna asks does not reach bank",
            "buy as anna is called again",
        ] {
            assert!(traces.iter().any(|trace| trace.iter().any(|said| said.starts_with(step))), "no seed says: {step}");
        }
        // Each run asks, and every ask is answered, or lost as its server stops.
        for trace in &traces {
            let count = |said: &str| trace.iter().filter(|step| step.starts_with(said)).count();
            assert!(count("buy as anna asks bank") > 0, "{trace:?}");
            let lost = count("bank did what buy as anna asked") + count("what buy as anna asks does not reach");
            assert_eq!(count("buy as anna asks bank"), count("bank answers buy as anna") + lost, "{trace:?}");
        }
    }
}

// What the clock runs asks too: a message, a job of `after`, and one of `every`, each run again when its server stops,
// and each of its time, however long the answer takes.
#[test]
fn what_the_clock_runs_is_answered_late() {
    holds(
        r#"
secret poet = model("https://api.anthropic.com/v1/messages", "claude-haiku-5-5", env("POET_KEY")) keeps nothing
secret mint = http("https://mint.example.com", env("MINT_KEY")) keeps nothing

record Bell {
  id: Id
  tone: Int
  verse: Text
}

shared bells: List[Bell] = []
shared price = 0
shared read = 0

effect cast(tone: Int) -> Id locks bells {
  allow anyone
  let id = Id.new()
  bells <- bells + [Bell { id: id, tone: tone, verse: "" }]
  after 0.ms engrave(id) key id else nothing
  after 1.min tune(id)
  id
}

effect engrave(poet: secret, id: Id) locks bells {
  allow caller == clock
  let some(bell) = bells[id] else { return }
  let verse = poet.ask("a verse for a bell of {bell.tone}")
  bells[id].verse <- verse
}

effect tune(mint: secret, id: Id) locks bells {
  allow caller == clock
  let some(bell) = bells[id] else { return }
  let near = mint.get[Int]("/tone/{bell.tone}")
  let exact = mint.get[Int]("/tone/{near}")
  bells[id].tone <- exact
}

effect melt(id: Id) locks bells {
  allow anyone
  drop bells[id]
}

effect weigh(mint: secret) locks price locks read {
  allow caller == clock
  let given = mint.get[Int]("/bronze")
  price <- given
  read <- read + 1
}

every 1.min { weigh() }

test "a bell" {
  session a
  poet.ask(_) -> "ding"
  mint.get("/tone/3") -> 5
  mint.get("/tone/5") -> 9
  mint.get("/bronze") -> 7
  let id = cast(3) as a
  expect bells[id].verse == "ding"
  at 2.min { expect bells[id].tone == 9 }
  at 8.min { expect read == 10 }
  expect price == 7
}

test "a bell that is melted while it is tuned" {
  session a
  poet.ask(_) -> "ding"
  mint.get(_) -> 5
  let id = cast(3) as a
  at 1.min { melt(id) as a }
  at 1.min { expect bells.length() == 0 }
}
"#,
        200,
    );
}

// A write to a database is done once, though the server stops after the database did it and before it heard so, and what
// a query reads comes late too. The test's own database has no key that would refuse a second row.
#[test]
fn a_write_is_done_once() {
    let program = r#"
secret shop = sqlite(env("SHOP"))

record Row {
  id: Id
  n: Int
}

shared kept = 0
shared found = 0

effect store(shop: secret, id: Id, n: Int) {
  allow anyone
  after 0.ms shop.exec("insert into rows (id, n) values ($1, $2)", id, n) key id then stored() else nothing
}

effect stored() locks kept {
  allow caller == clock
  kept <- kept + 1
}

effect look(shop: secret) locks found {
  allow anyone
  let rows = shop.query[Row]("select id, n from rows limit 10")
  found <- rows.length()
}
"#;
    let test = |last: &str| {
        format!(
            "{program}
test \"rows\" {{
  session a
  session b
  database shop \"create table rows (id blob, n integer)\"
  store(a, 1) as a
  store(b, 2) as b
  expect kept == 2
  look() as a
  expect found == {last}
}}
"
        )
    };
    holds(&test("2"), 200);
    for traces in steps(&test("99"), 400) {
        for step in ["shop did what the write", "what the write shop.exec", "look as a asks shop"] {
            assert!(traces.iter().any(|trace| trace.iter().any(|said| said.starts_with(step))), "no seed says: {step}");
        }
    }
}

// A message of a gate is taken once for its key at whichever node it comes, and one that a full queue refused is taken
// when it comes again, while what it sent waits for another system.
#[test]
fn a_message_of_a_gate_is_taken_once_wherever_it_comes() {
    holds(
        r#"
secret hook = env("HOOK")
secret mint = http("https://mint.example.com", env("MINT_KEY")) keeps nothing

shared coins = 0
shared worth = 0

gate melted secret hook key event: Text {
  strike(n: Int)
}

effect strike(n: Int) locks coins {
  allow caller == melted
  coins <- coins + n
  let sent = Id.new()
  after 0.ms price(n) key sent else nothing
}

effect price(mint: secret, n: Int) locks coins locks worth {
  allow caller == clock
  let each = mint.get[Int]("/each")
  worth <- worth + n * each
}

test "a coin" {
  mint.get("/each") -> 3
  gate melted key "evt_1" { strike(2) }
  gate melted key "evt_1" { strike(2) }
  expect coins == 2
  expect worth == 6
  queue coins full {
    gate melted key "evt_2" { strike(1) }
    expect failure busy
  }
  gate melted key "evt_2" { strike(1) }
  expect coins == 3
  expect worth == 9
}
"#,
        400,
    );
}

// A system that fails is met as it is said: the call fails, and what the clock runs asks again, and no more than it does
// on a server.
#[test]
fn a_system_that_is_down_is_asked_again() {
    holds(
        r#"
secret mint = http("https://mint.example.com", env("MINT_KEY")) keeps nothing

shared coins = 0

effect strike(mint: secret) locks coins {
  allow anyone
  let n = mint.get[Int]("/each")
  coins <- coins + n
}

effect order() {
  allow anyone
  let sent = Id.new()
  after 0.ms strike() key sent else nothing
}

test "a mint that is down" {
  mint.get("/each") -> status 503
  strike() as a
  expect failure unavailable
  order() as a
  mint.get("/each") -> 4
  at 1.min { expect coins == 4 }
}
"#,
        300,
    );
}

// The same seed meets the same, on one server and on nodes, whatever the machine does meanwhile.
#[test]
fn a_seed_waits_the_same_way_each_time() {
    let text = format!(
        "{SHOP}
test \"it is said\" {{
  bank.post(\"/charges\", _) -> \"taken\"
  let go = stock(5) as operator
  show(go) as operator
  buy(go) as anna
  buy(go) as bruno
  expect games[go].sold == 99
}}
"
    );
    assert_eq!(steps(&text, 40), steps(&text, 40));
}

const PAID: &str = r#"
secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing
secret mint = http("https://mint.example.com", env("MINT_KEY")) keeps nothing once by "Idempotency-Key"
secret poet = model("https://poet.example.com", "small", env("POET_KEY")) keeps nothing

shared sold = 0

effect buy(bank: secret, cents: Int) locks sold {
  allow anyone
  let said = bank.post("/charges", cents)
  sold <- sold + 1
}

effect strike(mint: secret, cents: Int) locks sold {
  allow anyone
  let said = mint.post("/charges", cents)
  sold <- sold + 1
}

effect sing(poet: secret, of: Text) {
  allow anyone
  let said = poet.ask(of)
}
"#;

// What was asked is counted by how it was asked, whatever was answered: one that failed was asked, and one that did not
// reach the system was not.
#[test]
fn a_test_counts_what_was_asked() {
    let prog = compiled(&format!(
        "{PAID}
test \"each as it was asked\" {{
  bank.post(_, _) -> \"taken\"
  expect history.of(bank.post(_, _)) == 0
  buy(40) as anna
  buy(60) as anna
  buy(60) as bruno
  expect history.of(bank.post(\"/charges\", _)) == 3
  expect history.of(bank.post(\"/charges\", 60)) == 2
  expect history.of(bank.post(_, 40)) == 1
  expect history.of(bank.post(\"/refunds\", _)) == 0
  expect history.of(bank.get(_)) == 0
  expect history.of(mint.post(_, _)) == 0
  bank.post(_, _) -> status 503
  buy(60) as anna
  expect failure unavailable
  expect history.of(bank.post(_, 60)) == 3
  bank.post(_, _) -> nothing
  buy(60) as anna
  expect failure unavailable
  expect history.of(bank.post(_, 60)) == 3
}}

test \"a model too\" {{
  poet.ask(_) -> \"la\"
  sing(\"rain\") as anna
  sing(\"snow\") as anna
  expect history.of(poet.ask(_)) == 2 and history.of(poet.ask(\"snow\")) == 1
}}

test \"each test begins with none\" {{
  expect history.of(bank.post(_, _)) + history.of(poet.ask(_)) == 0
}}
"
    ));
    assert_eq!(Tests::of(&prog).run(Ids::Seeded(1), None).failed, []);
}

// A server that stops between what it asks and its answer asks again. A service that is told by a key does it once, and
// one that is not does it twice, which the test finds.
#[test]
fn what_is_done_twice_is_found() {
    let paid = |effect: &str, service: &str| {
        format!(
            "{PAID}
test \"paid once\" {{
  {service}.post(\"/charges\", _) -> \"taken\"
  {effect}(40) as anna
  {effect}(60) as anna
  expect sold == 2
  expect history.of({service}.post(\"/charges\", 40)) == 1
  expect history.of({service}.post(\"/charges\", _)) == 2
}}
"
        )
    };
    holds(&paid("strike", "mint"), 300);
    let prog = compiled(&paid("buy", "bank"));
    for run in runs(&prog, 300).into_iter().flatten() {
        let broken = run.broken.expect("no seed pays twice");
        assert!(broken.stopped.why.contains("history.of(bank.post(\"/charges\", "), "{:?}", broken.stopped);
        let at = |said: &str| broken.trace.iter().position(|step| step.starts_with(said));
        let twice = at("bank did what buy as anna asked, and is not heard");
        assert!(twice.is_some() && twice < at("buy as anna is called again"), "{:?}", broken.trace);
    }
}
