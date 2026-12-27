//! What the lines of a test do (docs/design/tests.md), as the test is run, with what a server meets between them, and
//! with what a cluster does: a `for` takes each turn, `at` moves the clock by what is worked out, a call is made as the
//! person whose `Id` a value is, and what was not done gives nothing to read.

use skelpy_core::check::program::Program;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Broken, Failed, Ids, Tests};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let tree = DiskTree::new(std::env::temp_dir());
    let read = resolve_program(&read_source(text), &tree, "app.sky", false).0;
    Arc::new(read.unwrap_or_else(|mistake| panic!("{mistake:?}")))
}

// Each test holds, as it is run, and with what a server and three nodes meet.
fn holds(text: &str, seeds: u32) {
    let tests = Tests::of(&compiled(text));
    assert_eq!(tests.run(Ids::Seeded(1), None).failed, [], "as it is run");
    let on_nodes = tests.simulate_cluster(seeds, 1, 3).expect("it is placed");
    for run in tests.simulate(seeds, 1).into_iter().chain(on_nodes) {
        if let Some(Broken { seed, stopped, trace }) = run.broken {
            panic!("{}, seed {seed}: {}, {:?}\n{}", run.test, stopped.why, stopped.found, trace.join("\n"));
        }
    }
}

// Where the one test of a program stops as it is run, why, and what was found.
fn stops_as_run(tests: &Tests) -> (u32, String, Vec<String>) {
    let mut failed = tests.run(Ids::Seeded(1), None).failed;
    assert_eq!(failed.len(), 1, "{failed:?}");
    let Failed { stopped, .. } = failed.remove(0);
    (stopped.span.line, stopped.why, stopped.found)
}

// The same, which it is on a server and on three nodes too.
fn stops(text: &str) -> (u32, String, Vec<String>) {
    let tests = Tests::of(&compiled(text));
    let stopped = stops_as_run(&tests);
    let on_nodes = tests.simulate_cluster(5, 1, 3).expect("it is placed");
    for run in tests.simulate(5, 1).into_iter().chain(on_nodes) {
        let broken = run.broken.expect("each run stops").stopped;
        assert_eq!((broken.span.line, broken.why, broken.found), stopped);
    }
    stopped
}

const LAMP: &str = r#"
shared level = 0
shared turned: List[Id] = []

effect turn(by: Int) -> Int locks level locks turned {
  allow anyone
  if level + by > 10 { reject "the lamp goes to 10, and {level + by} is more" }
  level <- level + by
  turned <- turned + [caller]
  level
}
"#;

#[test]
fn a_for_takes_each_turn_in_order() {
    holds(
        &format!(
            "{LAMP}
test \"each step is brighter\" {{
  for by in 1..5 {{
    let level_now = turn(by) as anna
    expect level == level_now and level == by * (by + 1) / 2
  }}
  expect level == 10
}}

test \"a for in a for, an if, and a list that is worked out\" {{
  for a in [1, 2] {{
    for b in 0..a {{
      if b == 0 {{ turn(a) }} else {{ turn(b) }}
    }}
  }}
  for who in turned.filter(|who| who == operator) {{ expect who != operator }}
  expect level == 4
}}

test \"what is refused in a turn is said in it\" {{
  for by in [11, 12] {{
    turn(by)
    expect reject \"the lamp goes to 10, and {{by}} is more\"
  }}
  expect level == 0
}}
"
        ),
        25,
    );
}

#[test]
fn what_stops_a_turn_says_which() {
    let (line, why, found) = stops(&format!(
        "{LAMP}
test \"each step is brighter\" {{
  for by in 1..9 {{
    turn(by)
    expect level < 9
  }}
}}
"
    ));
    assert_eq!((line, &*why), (16, "expected level < 9"));
    assert_eq!(found, ["with by = 4", "level is 10"]);

    // A call that was not done is of the turn that made it, whether or not another comes.
    for list in ["[4, 9, 1]", "[4, 9]"] {
        let (line, why, found) = stops(&format!(
            "{LAMP}
test \"any step\" {{
  for by in {list} {{
    turn(by)
  }}
}}
"
        ));
        assert_eq!((line, &*why), (15, "turn was refused: reject \"the lamp goes to 10, and 13 is more\""));
        assert_eq!(found[0], "with by = 9");
    }
}

#[test]
fn at_moves_the_clock_by_what_is_worked_out() {
    const EGG: &str = r"
shared put: Option[Time] = none
shared done = 0

effect boil(for_long: Duration) locks put {
  allow anyone
  put <- some(now)
  after (for_long) ready()
}

effect ready() locks done { allow anyone  done <- done + 1 }
";
    holds(
        &format!(
            "{EGG}
test \"an egg is ready when its time is over\" for all (long in 1.min..12.min) {{
  boil(long)
  at (long - 1.min) {{ expect done == 0 }}
  at (1.min) {{ expect done == 1 }}
}}

test \"an egg is ready at a time\" {{
  boil(6.min)
  let when = put? + 6.min
  at (when) {{ expect done == 1 and when <= put? + 6.min }}
}}

test \"each egg of a list\" {{
  for long in [3.min, 7.min] {{
    boil(long)
    at (long) {{ expect put is some }}
  }}
  expect done == 2
}}
"
        ),
        25,
    );
    let back = |line: &str| {
        let (at, why, _) = stops_as_run(&Tests::of(&compiled(&format!(
            "{EGG}\ntest \"back\" {{\n  boil(1.min)\n  let long = -5.min\n  {line}\n}}\n"
        ))));
        assert_eq!(at, 16);
        why
    };
    assert_eq!(back("at (long) { expect done == 0 }"), "the clock of a test only goes on, and -5.min goes back");
    let before = back("at (Date.of(2020, 1, 1).at(\"00:00\", \"UTC\").time()) { expect done == 0 }");
    assert!(before.starts_with("the clock of a test only goes on, and 2020-01-01T00:00:00.000Z is before 2023-11-14T"));
}

const MARKS: &str = r#"
record Mark { by: Id  at: Int }
shared marks: List[Mark] = []

effect mark(at: Int) -> Id locks marks {
  allow anyone
  if at < 0 { reject "a mark is at 0 or more" }
  marks <- marks + [Mark { by: caller, at: at }]
  caller
}
"#;

#[test]
fn a_call_is_made_as_the_person_whose_id_a_value_is() {
    holds(
        &format!(
            "{MARKS}
test \"whoever they are\" for all (one: Id, other: Id) where one != other {{
  mark(1) as one
  mark(2) as other
  let who = mark(3) as one
  expect who == one and marks.map(|m| m.by) == [one, other, one]
}}

test \"by what a call gave, or a name of a window\" {{
  session anna
  let who = mark(1) as anna
  session bruno
  mark(2) as bruno
  mark(3) as who
  expect marks.map(|m| m.by) == [anna, bruno, anna]
}}

test \"each of a list\" {{
  session anna
  session bruno
  for who in [anna, bruno, anna] {{ mark(1) as who }}
  expect marks.map(|m| m.by) == [anna, bruno, anna]
}}
"
        ),
        40,
    );
}

// With no `as` a call is of the window that opened last, on every node the same.
#[test]
fn a_call_of_no_one_is_of_the_window_that_opened_last() {
    holds(
        &format!(
            "{MARKS}
test \"the last that is open\" {{
  mark(0)
  session anna
  mark(1)
  session bruno
  mark(2)
  mark(3) as anna
  mark(4)
  mark(5) as operator
  mark(6)
  close session bruno
  mark(7)
  let by = marks.filter(|m| m.at > 0).map(|m| m.by)
  expect by == [anna, bruno, anna, bruno, operator, bruno, anna]
}}
"
        ),
        60,
    );
}

#[test]
fn a_name_holds_nothing_of_a_call_that_was_not_done() {
    let (line, why, _) = stops(&format!(
        "{MARKS}
test \"what is not there\" {{
  let who = mark(-1) as anna
  expect reject \"a mark is at 0 or more\"
  expect marks == []
  mark(1) as who
}}
"
    ));
    assert_eq!((line, &*why), (16, "who holds nothing, since mark was refused: reject \"a mark is at 0 or more\""));
}

#[test]
fn how_a_call_ended_is_said_with_values() {
    holds(
        &format!(
            "{LAMP}
test \"it says how far\" for all (one in 1..11, more in 10..20) {{
  turn(one)
  turn(more)
  expect reject \"the lamp goes to 10, and {{one + more}} is more\"
  turn(0)
  expect done or reject \"it never says this\"
}}
"
        ),
        25,
    );
    let (line, why, found) = stops(&format!(
        "{LAMP}
test \"it says how far\" {{
  turn(14)
  expect done or reject \"the lamp goes to 10, and {{4 + 9}} is more\"
}}
"
    ));
    assert_eq!((line, &*why), (15, "expected done or reject \"the lamp goes to 10, and 13 is more\""));
    assert_eq!(found, ["line 14: turn was refused: reject \"the lamp goes to 10, and 14 is more\""]);
}

#[test]
fn a_refusal_is_said_around_what_is_not_known() {
    let one = |said: &str| format!("{LAMP}\ntest \"too bright\" {{\n  turn(12)\n  expect reject {said}\n}}\n");
    for said in [
        "\"the lamp goes to {_}, and {_} is more\"",
        "\"{_}, and 12 is more\"",
        "\"the lamp goes to 10{_}\"",
        "\"the lamp goes to 10{ _ }{level + 12}{_}more\"",
        "\"\"\"the lamp{{_}}\"\"\"",
        "\"{_}\"",
    ] {
        holds(&one(said), 5);
    }
    let refused = "line 14: turn was refused: reject \"the lamp goes to 10, and 12 is more\"";
    for (said, shown) in [
        // What stands between two texts is before the end, and each text is after the one before it.
        ("\"the lamp goes to 10, and {_}and 12 is more\"", "\"the lamp goes to 10, and {_}and 12 is more\""),
        ("\"the lamp{_}more{_}is more\"", "\"the lamp{_}more{_}is more\""),
        ("\"{_}and {level + 13} is more\"", "\"{_}and 13 is more\""),
        ("\"{_}more \\{_\\}\"", "\"{_}more \\{_\\}\""),
    ] {
        assert_eq!(stops(&one(said)), (15, format!("expected reject {shown}"), vec![refused.to_string()]));
    }
}
