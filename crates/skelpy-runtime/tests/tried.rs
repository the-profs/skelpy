//! `test "..." for all (...)` (docs/design/tests.md): the values of every kind are of that kind, are written and read
//! back as they are, and reach the ends of it; the same seed makes the same; what breaks a test is said by the smallest
//! values that break it, whichever seed found it; and a `where`, and a value that reads another, hold of every one.

use skelpy_core::check::program::Program;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Ids, Tests};
use std::fmt::Write;
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let tree = DiskTree::new(std::env::temp_dir());
    let read = resolve_program(&read_source(text), &tree, "app.sky", false).0;
    Arc::new(read.unwrap_or_else(|mistake| panic!("{mistake:?}")))
}

// Each test holds, as it is run and with what a server meets on one node.
fn holds(text: &str, runs: u32) {
    let tests = Tests::of(&compiled(text));
    assert_eq!(tests.run(Ids::Seeded(1)), [], "as it is run");
    for run in tests.simulate(runs, 1) {
        if let Some(broken) = run.broken {
            panic!("{}, seed {}: {}, {:?}", run.test, broken.seed, broken.stopped.why, broken.stopped.found);
        }
    }
}

// What a test is said to break with, from each of these seeds that breaks it.
fn smallest(text: &str, seeds: std::ops::Range<u32>) -> Vec<String> {
    let tests = Tests::of(&compiled(text));
    let with =
        |found: &[String]| found.iter().filter_map(|line| line.strip_prefix("with ")).collect::<Vec<_>>().join(", ");
    seeds
        .filter_map(|seed| tests.simulate(1, seed).remove(0).broken)
        .map(|broken| with(&broken.stopped.found))
        .collect()
}

// Each of a kind is read back from its JSON, and from the log, as what it was.
#[test]
fn a_value_of_each_kind_is_read_back_as_it_was() {
    const KINDS: [&str; 34] = [
        "Int",
        "i8",
        "u8",
        "i16",
        "u16",
        "i32",
        "u32",
        "u64",
        "i128",
        "u128",
        "Decimal",
        "Float",
        "Text",
        "Bool",
        "Id",
        "Time",
        "Duration",
        "Date",
        "TimeOfDay",
        "Zone",
        "Zoned",
        "Bytes",
        "Money[eur]",
        "Json",
        "Option[Int]",
        "Option[Option[Text]]",
        "Result[Int, Text]",
        "List[Text]",
        "Set[Date]",
        "Map[Text, List[Int]]",
        "(Int, Text, Bool)",
        "Shape",
        "Crate",
        "Page[Shape]",
    ];
    let mut text = String::from(
        "enum Shape { Dot, Circle(Int), Group(List[Shape]) }
record Crate { label: Text, sides: (Int, Int), inside: Option[Shape], prices: Map[Text, Money[usd]] }
record Page[T] { rows: List[T], next: Option[Int] }
",
    );
    for (at, kind) in KINDS.iter().enumerate() {
        // JSON writes `some(none)` as it does `none`, so one of these is read back from the log alone.
        let json = if *kind == "Option[Option[Text]]" {
            String::new()
        } else {
            format!("expect Json.read[{kind}](Json.write(value)) == ok(value)")
        };
        let _ = write!(
            text,
            "shared kept_{at}: Option[{kind}] = none
effect keep_{at}(value: {kind}) {{
  allow anyone
  kept_{at} <- some(value)
}}
test \"{kind}\" for all (value: {kind}) {{
  {json}
  keep_{at}(value)
  expect kept_{at} == some(value)
}}
"
        );
    }
    holds(&text, 100);
}

// The simplest that breaks a rule is found from each seed that breaks it, by a rule of each form. Of two as simple, as
// `[1, 0]` and `[0, -1]`, it is the one that the seed is nearer to.
#[test]
fn the_smallest_values_that_break_a_rule_are_said() {
    let rules: [(&str, &str, &[&str]); 19] = [
        ("n: Int", "n < 1000", &["n = 1000"]),
        ("n: Int", "n > -40", &["n = -40"]),
        ("n in 10..5000", "n < 77", &["n = 77"]),
        ("n: Decimal", "n < 2.5", &["n = 3"]),
        ("price: Money[eur]", "price < 700 eur", &["price = 700 eur"]),
        ("t: Text", "t.length() < 3", &["t = \"aaa\""]),
        ("xs: List[Int]", "xs.length() < 4", &["xs = [0, 0, 0, 0]"]),
        ("xs: List[Int]", "xs.sort() == xs", &["xs = [1, 0]", "xs = [0, -1]"]),
        ("xs: List[Int]", "xs.unique() == xs", &["xs = [0, 0]"]),
        ("a: Int, b: Int", "a <= b or b < 60", &["a = 61, b = 60"]),
        ("a: Int, b: Int", "a != b or b < 60", &["a = 60, b = 60"]),
        ("a: Json, xs: List[Json]", "xs == []", &["a = Null, xs = [Null]"]),
        ("a: Option[Int], xs: List[Shape]", "xs == []", &["a = none, xs = [Dot]"]),
        ("s: Shape", "circles(s) < 2", &["s = Group([Circle(0), Circle(0)])"]),
        ("m: Map[Text, Int]", "m.length() < 2", &["m = [\"\": 0, \"a\": 0]"]),
        ("d: Duration", "d < 90.s", &["d = 1min 30s"]),
        ("o: Option[Int]", "o is none", &["o = some(0)"]),
        ("r: Result[Int, Text]", "r is ok(_)", &["r = err(\"\")"]),
        ("pair: (Int, Bool)", "not pair.1", &["pair = (0, true)"]),
    ];
    for (values, rule, said) in rules {
        let found = smallest(
            &format!(
                "enum Shape {{ Dot, Circle(Int), Group(List[Shape]) }}
pure circles(shape: Shape) -> Int {{
  match shape {{
    Dot -> 0
    Circle(_) -> 1
    Group(all) -> all.map(circles).sum()
  }}
}}
test \"it\" for all ({values}) {{ expect {rule} }}
"
            ),
            1..201,
        );
        assert!(found.len() > 3, "{values}, {rule}: only {} of 200 seeds break it", found.len());
        let others: Vec<&String> = found.iter().filter(|one| !said.contains(&one.as_str())).collect();
        let (many, all) = (others.len(), found.len());
        assert!(others.is_empty(), "{values}, {rule}: {many} of {all} are {others:?}, not {said:?}");
    }
}

// The ends of a kind, what the program names, and what is beside it are among the values of the first runs.
#[test]
fn the_ends_of_a_kind_and_what_the_program_names_are_tried() {
    let tests = [
        ("n: Int", "n < 9_223_372_036_854_775_807"),
        ("n: Int", "n > -9_223_372_036_854_775_807"),
        ("n: u8", "n < 255"),
        ("n: i16", "n > -32768"),
        ("n: Int", "n != 48_151_623"),
        ("n: Int", "n != 48_151_623 + 1"),
        ("price: Money[jpy]", "price != 8_675_309 jpy"),
        ("d: Duration", "d != 1234567.s"),
        ("word: Text", "word != \"abracadabra\""),
        ("xs: List[Int]", "xs != []"),
        ("xs: List[Int]", "xs.length() < 12"),
        ("t: Text", "t.length() == t.bytes().length()"),
        ("day: Date", "day.month() != 2 or day.day() != 29"),
        ("a: Id, b: Id", "a != b"),
        ("s: Shape", "s != Dot"),
        ("s: Shape", "not (s is Group(_))"),
    ];
    for (values, rule) in tests {
        let shapes = "enum Shape { Dot, Circle(Int), Group(List[Shape]) }";
        let text = format!("{shapes}\ntest \"it\" for all ({values}) {{ expect {rule} }}\n");
        let failed = Tests::of(&compiled(&text)).run(Ids::Seeded(1));
        assert_eq!(failed.len(), 1, "none of the values of {values} breaks {rule}");
    }
}

// Every value holds what the `where` says, and one that reads another is of it, as each is chosen and as it is reduced.
#[test]
fn a_test_is_run_with_no_value_it_is_not_for() {
    let text = "
test \"it holds\" for all (low in 0..50, high in low..60, xs: List[Int]) where high > low + 2 and xs.length() < 3 {
  expect low < 50 and high > low + 2 and high < 60 and xs.length() < 3
}

test \"one that breaks\" for all (low in 3..50, high in low..60, name in [\"ash\", \"elm\"]) where high > low + 2 {
  expect low < 3
}
";
    let failed = Tests::of(&compiled(text)).run(Ids::Seeded(1));
    let said: Vec<(&str, &[String])> =
        failed.iter().map(|one| (one.test.as_str(), one.stopped.found.as_slice())).collect();
    let with = ["with low = 3", "with high = 6", "with name = \"ash\""].map(String::from);
    assert_eq!(said, [("one that breaks", &with[..])]);
}

// A smaller value that breaks the test at another line, or for another reason, is not what is said to break it.
#[test]
fn what_breaks_a_test_is_reduced_as_what_it_is() {
    let text = "
test \"two\" for all (n: Int) {
  expect n < 100 or n > 200
  expect 100 / n < 1000
}
";
    let tests = Tests::of(&compiled(text));
    let mut said: Vec<(u32, Vec<String>)> = (1..200)
        .filter_map(|seed| tests.simulate(1, seed).remove(0).broken)
        .map(|broken| (broken.stopped.span.line, broken.stopped.found))
        .collect();
    said.sort();
    said.dedup();
    let with = |n: &str| vec![format!("with n = {n}")];
    assert_eq!(said, [(3, with("100")), (4, with("0"))]);
}

// A seed gives the same values each time, on one node and on more, and the same way to the smallest.
#[test]
fn a_seed_breaks_a_test_the_same_way_each_time() {
    let text = "
shared shelves: Map[Text, Int] = [:]

effect put(name: Text, many: Int) {
  allow anyone
  shelves[name] <- shelves[name].default(0) + many
}

invariant shelves.values().all(|many| many < 500)

test \"a shelf\" for all (name: Text, first in 0..400, then in 0..400) {
  put(name, first)
  put(name, then)
  expect shelves[name] == some(first + then)
}
";
    let prog = compiled(text);
    for seed in 1..30 {
        let once = Tests::of(&prog).simulate(1, seed);
        assert_eq!(once, Tests::of(&prog).simulate(1, seed));
        let nodes = |many| Tests::of(&prog).simulate_cluster(1, seed, many).expect("it is placed").remove(0).broken;
        assert_eq!(nodes(2), nodes(2));
        let found = |broken: Option<skelpy_runtime::world::Broken>| broken.map(|broken| broken.stopped.found);
        assert_eq!(
            found(once[0].broken.clone()).map(|found| found[..3].to_vec()),
            found(nodes(3)).map(|found| found[..3].to_vec())
        );
    }
}

// Values that no choice makes, and a header that stops, are said at their place.
#[test]
fn a_header_that_gives_no_value_is_said_where_it_is() {
    for (header, line, why) in [
        ("(n: Int) where n > 5 and n < 5", 1, "this holds of none of the values chosen in 1000 tries"),
        ("(n in 5..5)", 1, "a list here was empty in each of 1000 tries"),
        ("(n in 0..3) where 10 / n > 0", 1, "division by zero"),
    ] {
        let failed =
            Tests::of(&compiled(&format!("test \"it\" for all {header} {{ expect 1 > 0 }}"))).run(Ids::Seeded(1));
        let said: Vec<_> = failed.iter().map(|one| (one.stopped.span.line, one.stopped.why.as_str())).collect();
        assert_eq!(said, [(line, why)], "{header}");
    }
}
