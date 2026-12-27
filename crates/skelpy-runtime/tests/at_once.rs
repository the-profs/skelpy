//! `at once { ... }`, in a test (docs/design/tests.md): its calls are made at the same moment. As the test is run they
//! are made in their order; a simulation makes them in any, the next while those before it wait, and says of each how
//! it ended to the lines after the block.

use skelpy_core::check::program::Program;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Broken, Failed, Ids, Simulated, Tests};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let tree = DiskTree::new(std::env::temp_dir());
    let read = resolve_program(&read_source(text), &tree, "app.sky", false).0;
    Arc::new(read.unwrap_or_else(|mistake| panic!("{mistake:?}")))
}

// The runs of each test, on one server and on three nodes.
fn runs(prog: &Arc<Program>, runs: u32) -> [Vec<Simulated>; 2] {
    let tests = Tests::of(prog);
    [tests.simulate(runs, 1), tests.simulate_cluster(runs, 1, 3).expect("it is placed")]
}

// Each test holds, as it is run and with what a server and a cluster meet.
fn holds(text: &str, seeds: u32) {
    let prog = compiled(text);
    assert_eq!(Tests::of(&prog).run(Ids::Seeded(1), None).failed, [], "as it is run");
    for run in runs(&prog, seeds).into_iter().flatten() {
        if let Some(Broken { seed, stopped, trace }) = run.broken {
            panic!("{}, seed {seed}: {}, {:?}\n{}", run.test, stopped.why, stopped.found, trace.join("\n"));
        }
    }
}

// Why the one test of a program stops, with what was found, as it is run.
fn stops(text: &str) -> (String, Vec<String>) {
    let mut failed = Tests::of(&compiled(text)).run(Ids::Seeded(1), None).failed;
    assert_eq!(failed.len(), 1, "{failed:?}");
    let Failed { stopped, .. } = failed.remove(0);
    (stopped.why, stopped.found)
}

const IDEAS: &str = r#"
shared ideas: List[Text] = []

effect think(idea: Text) -> Int locks ideas {
  allow anyone
  if ideas.length() >= 3 { reject "three are enough" }
  ideas <- ideas + [idea]
  ideas.length()
}
"#;

// Each is made, once, and what it gives is named for the lines after the block, whichever comes first.
#[test]
fn each_call_is_made_once_in_any_order() {
    holds(
        &format!(
            "{IDEAS}
test \"each has a place of its own\" {{
  at once {{
    let wheel = think(\"a wheel\") as anna
    let boat = think(\"a boat\") as bruno
    let kite = think(\"a kite\") as anna
  }}
  expect Set.of([wheel, boat, kite]) == Set.of([1, 2, 3])
  expect ideas[wheel - 1] == \"a wheel\" and ideas[boat - 1] == \"a boat\" and ideas[kite - 1] == \"a kite\"
}}

test \"what each is given is what was so before the first\" {{
  think(\"fire\") as anna
  expect ideas.length() == 1
  at once {{
    think(\"{{ideas.length()}} before\") as anna
    think(\"{{ideas.length()}} before\") as bruno
  }}
  expect ideas == [\"fire\", \"1 before\", \"1 before\"]
}}
"
        ),
        300,
    );
}

// As it is run the first goes first, and in some seed, on one server and on three nodes, another does.
#[test]
fn any_of_them_may_be_first() {
    let prog = compiled(&format!(
        "{IDEAS}
test \"the wheel was first\" {{
  at once {{
    let wheel = think(\"a wheel\") as anna
    let boat = think(\"a boat\") as bruno
  }}
  expect wheel == 1
}}
"
    ));
    assert_eq!(Tests::of(&prog).run(Ids::Seeded(1), None).failed, []);
    for run in runs(&prog, 50).into_iter().flatten() {
        assert_eq!(run.broken.expect("the wheel is always first").stopped.found[0], "wheel is 2");
    }
}

// A line after the block says how one of them ended, whichever it was, and one that was not done is said by a line.
#[test]
fn each_that_was_not_done_is_said_after_the_block() {
    let four = |after: &str| {
        format!(
            "{IDEAS}
test \"three are enough\" {{
  at once {{
    think(\"a wheel\") as anna
    think(\"a boat\") as bruno
    think(\"a kite\") as carla
    think(\"a sail\") as anna
    think(\"a drum\") as dario
  }}
{after}
}}
"
        )
    };
    let twice = "  expect reject \"three are enough\"\n  expect reject \"three are enough\"\n";
    holds(&four(&format!("{twice}  expect ideas.length() == 3")), 200);
    let help = "help: if it should, say so after the block: expect reject \"three are enough\", or expect done or reject \
                \"three are enough\" of them all";
    assert_eq!(
        stops(&four("  expect reject \"three are enough\"\n  expect ideas.length() == 3")),
        ("think was refused: reject \"three are enough\"".into(), vec![help.into()])
    );
    let (why, found) = stops(&four(&format!("{twice}  expect failure busy")));
    assert_eq!(why, "expected failure busy");
    assert_eq!(found, ["line 13: think was done", "line 14: think was done", "line 15: think was done"]);

    // How many are refused may not be known: one line says it of each of those that no other said so of.
    holds(&four("  expect done or reject \"three are enough\"\n  expect ideas.length() == 3"), 200);
    holds(&four("  expect reject \"three are enough\"\n  expect done or reject \"three are enough\""), 50);
    let (why, found) = stops(&four("  expect done or reject \"two are enough\" or failure busy"));
    assert_eq!(why, "expected done or reject \"two are enough\" or failure busy");
    let refused = ["line 16", "line 17"].map(|line| format!("{line}: think was refused: reject \"three are enough\""));
    assert_eq!(found, refused);
}

// A `for` makes one for each of a list, each with what it reads of its item, and those of one window come in the order
// it made them, whatever a server and a cluster meet; those of two windows come in any.
#[test]
fn a_for_makes_a_call_for_each_of_a_list() {
    holds(
        &format!(
            "{IDEAS}
test \"each is there\" {{
  at once {{
    for idea in [\"a wheel\", \"a boat\"] {{
      let long = \"{{idea}} of wood\"
      think(long) as bruno
    }}
    think(\"a kite\") as anna
  }}
  expect Set.of(ideas) == Set.of([\"a wheel of wood\", \"a boat of wood\", \"a kite\"])
}}

test \"none is there\" {{
  at once {{ for idea in ideas {{ think(idea) as anna }} }}
  expect ideas == []
}}

test \"those of one window are in their order\" {{
  at once {{
    for idea in [\"one\", \"two\"] {{ think(idea) as anna }}
    think(\"other\") as bruno
  }}
  expect ideas.filter(|idea| idea != \"other\") == [\"one\", \"two\"]
}}
"
        ),
        100,
    );
    let prog = compiled(&format!(
        "{IDEAS}
test \"anna is first\" {{
  at once {{
    for idea in [\"one\", \"two\"] {{ think(idea) as anna }}
    think(\"other\") as bruno
  }}
  expect ideas[0] == \"one\"
}}
"
    ));
    for run in runs(&prog, 50).into_iter().flatten() {
        assert_eq!(run.broken.expect("the other is never first").stopped.why, "expected ideas[0] == \"one\"");
    }
    // What stops one of them, or refuses it, says of which it is.
    let bids = |after: &str| {
        format!(
            "{IDEAS}
test \"it stops\" {{
  at once {{ for (one, two) in [(\"a wheel\", \"a boat\"), (\"a kite\", \"a sail\")] {{
    for idea in [one, two] {{ think(idea) as anna }}
  }} }}
{after}
}}
"
        )
    };
    let (why, found) = stops(&bids(""));
    assert_eq!(why, "think was refused: reject \"three are enough\"");
    assert_eq!(found[..2], ["with (one, two) = (\"a kite\", \"a sail\")", "with idea = \"a sail\""]);
    let (why, found) = stops(&bids("  expect done or failure busy"));
    assert_eq!(why, "expected done or failure busy");
    let refused = "line 13, with (one, two) = (\"a kite\", \"a sail\"), with idea = \"a sail\": think was refused: \
                   reject \"three are enough\"";
    assert_eq!(found, [refused]);
    let (why, found) = stops(&format!(
        "{IDEAS}
test \"it stops\" {{
  at once {{ for many in [1, 0] {{ think(\"{{6 / many}}\") as anna }} }}
}}
"
    ));
    assert_eq!((&*why, &*found[0]), ("division by zero", "with many = 0"));
}

const SHOP: &str = r#"
secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing once by "Idempotency-Key"

record Game {
  id: Id
  copies: Int
}

shared games: List[Game] = []

effect stock(copies: Int) -> Id locks games {
  allow caller == operator
  let id = Id.new()
  games <- games + [Game { id: id, copies: copies }]
  id
}

// The money is asked for before the copy is taken off the shelf.
effect buy(bank: secret, id: Id) locks games {
  allow anyone
  let some(game) = games[id] else { reject "no such game" }
  if game.copies < 1 { reject "sold out" }
  let said = bank.post("/charges", 40)
  games[id].copies <- game.copies - 1
}

// The copy is taken off the shelf, and then the money is asked for.
effect take(id: Id) locks games {
  allow anyone
  let some(game) = games[id] else { reject "no such game" }
  if game.copies < 1 { reject "sold out" }
  games[id].copies <- game.copies - 1
  let sale = Id.new()
  after 0.ms charge(id) key sale else nothing
}

effect charge(bank: secret, id: Id) {
  allow caller == clock
  let said = bank.post("/charges", 40)
}
"#;

fn last_copy(effect: &str) -> String {
    format!(
        "{SHOP}
test \"the last copy is sold once\" {{
  bank.post(\"/charges\", _) -> \"taken\"
  let chess = stock(1) as operator
  at once {{
    {effect}(chess) as anna
    {effect}(chess) as bruno
  }}
  expect reject \"sold out\"
  expect games[chess].copies == 0
  expect history.of(bank.post(\"/charges\", _)) == 1
}}
"
    )
}

// Two that wait for a bank at once both see the last copy, and both pay: the test holds as it is run, and a simulation
// finds it. An effect that takes the copy first is right in every seed.
#[test]
fn a_call_goes_on_while_another_waits() {
    holds(&last_copy("take"), 300);
    let prog = compiled(&last_copy("buy"));
    assert_eq!(Tests::of(&prog).run(Ids::Seeded(1), None).failed, []);
    for run in runs(&prog, 100).into_iter().flatten() {
        let broken = run.broken.expect("no seed pays twice");
        assert_eq!(broken.stopped.why, "expected history.of(bank.post(\"/charges\", _)) == 1");
        assert_eq!(broken.stopped.found, ["history.of(bank.post(\"/charges\", _)) is 2"]);
        // Each is said as its window made it, also where another node runs it.
        for who in ["anna", "bruno"] {
            let asks = format!("buy as {who} asks bank");
            assert!(broken.trace.iter().any(|step| step.starts_with(&asks)), "{:?}", broken.trace);
        }
    }
}

// A server that stops while several wait has each called again, and does each once; and a gate's message that comes
// twice at the same moment is taken once, though it finds the queue held.
#[test]
fn a_server_that_stops_or_is_busy_does_each_once() {
    holds(
        r#"
secret hook = env("HOOK")
secret mint = http("https://mint.example.com", env("MINT_KEY")) keeps nothing once by "Idempotency-Key"

shared struck: List[Int] = []

gate ring secret hook key event: Text {
  rung(n: Int)
}

effect rung(n: Int) locks struck {
  allow caller == ring
  struck <- struck + [n]
}

effect strike(mint: secret, n: Int) locks struck {
  allow anyone
  let said = mint.post("/coins", n)
  struck <- struck + [n]
}

test "each is struck" {
  mint.post(_, _) -> "done"
  at once {
    strike(1) as anna
    gate ring key "a" { rung(2) }
    strike(4) as bruno
    gate ring key "a" { rung(2) }
    strike(8) as anna
  }
  expect struck.length() == 4 and Set.of(struck) == Set.of([1, 2, 4, 8])
  expect history.of(mint.post(_, _)) == 3
}

test "what is so of the lines around it is so of each" {
  mint.post(_, 1) -> "done"
  mint.post(_, 2) -> status 503
  at 5.s {
    at once {
      strike(1) as anna
      strike(2) as bruno
    }
    expect failure unavailable
    queue struck full {
      at once {
        strike(1) as anna
        strike(1) as bruno
      }
      expect failure busy
      expect failure busy
    }
  }
  expect struck == [1]
}
"#,
        400,
    );
}

// An invariant holds after each of them, and not only once the block ends; and so after each line of any other block.
#[test]
fn every_invariant_holds_between_them() {
    let moved = |lines: &str| {
        format!(
            "shared left = 3
shared right = 0
invariant left + right == 3

effect from_left() locks left {{
  allow anyone
  left <- left - 1
}}

effect to_right() locks right {{
  allow anyone
  right <- right + 1
}}

test \"one is moved\" {{
  {lines}
}}
"
        )
    };
    for lines in [
        "at once { from_left() as anna  to_right() as anna }",
        "at 5.s { from_left() as anna  to_right() as anna }",
        "if left == 3 { from_left() as anna  to_right() as anna }",
    ] {
        let (why, found) = stops(&moved(lines));
        assert_eq!(why, "invariant left + right == 3 does not hold", "{lines}");
        assert_eq!(found, ["left + right is 2", "after line 16"], "{lines}");
    }
}
