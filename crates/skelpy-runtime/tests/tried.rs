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
    assert_eq!(tests.run(Ids::Seeded(1), None).failed, [], "as it is run");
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
    let rules: [(&str, &str, &[&str]); 29] = [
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
        ("d: Duration", "d < 90.s", &["d = 90.s"]),
        ("o: Option[Int]", "o is none", &["o = some(0)"]),
        ("r: Result[Int, Text]", "r is ok(_)", &["r = err(\"\")"]),
        ("pair: (Int, Bool)", "not pair.1", &["pair = (0, true)"]),
        // One that a smaller one does not break, or that breaks it because it is there twice.
        ("n: Int", "n < 100 or n % 7 != 3", &["n = 101"]),
        ("n in 0..5000", "n < 1000 or n % 10 != 7", &["n = 1007"]),
        ("a: Text, b: Text", "a != b or a.length() < 3", &["a = \"aaa\", b = \"aaa\""]),
        ("a: List[Int], b: List[Int]", "a != b or a.max().default(0) < 5", &["a = [5], b = [5]"]),
        ("all: List[Text]", "all.unique() == all or all.has(\"\")", &["all = [\"a\", \"a\"]"]),
        // A number with a point is the shortest to write.
        ("x: Float", "x < 2.5", &["x = 3.0"]),
        ("x: Float", "x < 0.25 or x > 0.35", &["x = 0.3"]),
        ("x: Float", "x < 1000000000000000000000000.0", &["x = 1e+24"]),
        ("n: Decimal", "n < 0.25 or n > 0.35", &["n = 0.3"]),
        ("a: Float, b: Float", "a <= b or b < 0.5", &["a = 2.0, b = 1.0", "a = 1.0, b = 0.5"]),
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

// A range is of any kind whose values are some way from one another: each is in it, its first and its last among them, and
// one that breaks a test is the simplest of those that do.
#[test]
fn a_range_is_of_amounts_lengths_days_and_times_as_of_numbers() {
    const NOON: &str = "Date.of(2024, 2, 1).at(\"12:00\", \"UTC\").time()";
    let ranges = [
        ("1 eur", "50000 eur", "32145 eur", "32145 eur"),
        ("-300 usd", "300 usd", "120 usd", "120 usd"),
        ("0.5", "10.25", "7.0", "7"),
        ("-5.5", "5.5", "1.25", "2"),
        ("0.001", "0.002", "0.0015", "0.0015"),
        ("Float.of(0.5)", "Float.of(1000)", "Float.of(700)", "700.0"),
        (
            "Float.of(1)",
            "Float.parse(\"1e300\").default(Float.of(2))",
            "Float.parse(\"1e200\").default(Float.of(2))",
            "1e+200",
        ),
        ("5.min", "3.hours", "90.min", "90.min"),
        ("Date.of(2024, 1, 1)", "Date.of(2027, 1, 1)", "Date.of(2025, 6, 3)", "Date.of(2025, 6, 3)"),
        ("\"09:00\"", "\"17:30\"", "\"13:15\"", "\"13:15\""),
        (NOON, &format!("{NOON} + 40.days"), &format!("{NOON} + 3.days"), "2024-02-04T12:00:00.000Z"),
        ("u8.of(3)", "250", "200", "200"),
        ("i128.of(-9)", "170141183460469231731687303715884105727", "77", "77"),
        ("u128.of(3)", "340282366920938463463374607431768211455", "200", "200"),
        ("-9223372036854775807", "9223372036854775807", "5000", "5000"),
    ];
    for (from, to, at, said) in ranges {
        let test = |rule: &str| format!("test \"it\" for all (x in {from}..{to}) {{ expect {rule} }}\n");
        holds(&test(&format!("x >= {from} and x < {to}")), 200);
        let broken = smallest(&test(&format!("x < {at}")), 1..60);
        assert!(!broken.is_empty() && broken.iter().all(|with| with == &format!("x = {said}")), "{from}: {broken:?}");
        let ends = Tests::of(&compiled(&test(&format!("x != {from}")))).run(Ids::Seeded(1), None).failed;
        assert_eq!(ends.len(), 1, "the first of {from}..{to} is never tried");
    }
    // One that reads another is of it, however small they are made.
    let text = "test \"it\" for all (low in 1 eur..100 eur, high in low..200 eur) { expect high < 150 eur }\n";
    let broken = smallest(text, 1..60);
    assert!(broken.iter().all(|with| with == "low = 1 eur, high = 150 eur"), "{broken:?}");
    let none = Tests::of(&compiled("test \"it\" for all (x in 5.min..5.min) { expect x > 0.ms }\n"));
    let failed = none.run(Ids::Seeded(1), None).failed;
    assert_eq!(failed[0].stopped.why, "a list or a range here was empty in each of 100000 tries");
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
        ("t: Text", "t.length() % 2 == 0"),
        ("t: Text", "t.length() != 137"),
        ("xs: List[Int]", "xs.length() != 211"),
        ("t: Text", "not t.contains(\"=>\")"),
        ("x: Float", "x != 0.875"),
        ("x: Float", "x <= 0.875 or x > 0.8750000001"),
        ("n: Decimal", "n != 19.99"),
        ("day: Date", "day != Date.of(2031, 5, 17)"),
        ("opens: TimeOfDay", "opens != \"18:45\""),
        ("at: TimeOfDay", "at < \"23:59:59.999\""),
        ("a: Text, b: Text", "a != b or a.length() < 4"),
        ("a: Text, b: Text", "a == b or a.length() < 2 or not b.starts_with(a)"),
        ("a: Crate, b: Crate", "a != b"),
        ("xs: List[Crate]", "xs.unique_by(|x| (x.label, x.sides)).length() == xs.length()"),
        ("xs: List[Crate], x: Crate", "not xs.has(x)"),
        ("one: Crate", "one.weight != 48_151_623"),
        ("one: Crate, n: Int", "n != 3_141_592"),
        ("price in 1 eur..900_000 eur", "price != 48_151 eur"),
        ("rate in 0.0..10_000.0", "rate != 19.99"),
        ("long in 0.ms..100.days", "long != 1234567.s"),
        ("day in Date.of(1990, 1, 1)..Date.of(2100, 1, 1)", "day != Date.of(2031, 5, 17)"),
        ("opens in \"08:00\"..\"20:00\"", "opens != \"18:45\""),
        ("n in u32.of(0)..4_000_000_000", "n != 3_141_592_653"),
    ];
    for (values, rule) in tests {
        let shapes = "enum Shape { Dot, Circle(Int), Group(List[Shape]) }
record Crate { label: Text, weight: Int, sides: (Int, Int) }";
        let text = format!("{shapes}\ntest \"it\" for all ({values}) {{ expect {rule} }}\n");
        let failed = Tests::of(&compiled(&text)).run(Ids::Seeded(1), None).failed;
        assert_eq!(failed.len(), 1, "none of the values of {values} breaks {rule}");
    }
}

// What the lines of a test reach is tried whole, however much else the program writes, and what is on each side of it: a
// number in a pure that a pure calls, one in an effect, and one in a rule of the state.
#[test]
fn each_number_that_the_lines_of_a_test_reach_is_tried() {
    let others: String = (0..300).fold(String::new(), |mut all, n| {
        let _ = writeln!(all, "pure other_{n}(n: Int) -> Int {{ n + {} }}", 1000 + n * 17);
        all
    });
    let reached = "
shared stones: List[Stone] = []
record Stone { id: Id, weight: Int }

pure step_1(n: Int) -> Int { if n > 48_151 { 1 } else { 0 } }
pure step_2(n: Int) -> Int { if n == 62_342 { 5 } else { step_1(n) } }

effect take(weight: Int) locks stones {
  allow anyone
  if weight == 71_113 { reject \"it is stuck\" }
  stones <- stones + [Stone { id: Id.new(), weight: weight }]
}

invariant stones.all(|stone| stone.weight != 83557)
";
    let tests = [
        ("step_1(n) == 0 or n > 48152", "expected step_1(n) == 0 or n > 48152"),
        ("step_2(n) < 5", "expected step_2(n) < 5"),
        ("n == n", "take was refused: reject \"it is stuck\""),
    ];
    for (rule, why) in tests {
        let take = if rule == "n == n" { "take(n)" } else { "" };
        let text = format!("{others}{reached}\ntest \"it\" for all (n: Int) {{\n  {take}\n  expect {rule}\n}}\n");
        let failed = Tests::of(&compiled(&text)).run(Ids::Seeded(1), None).failed;
        assert_eq!(failed.iter().map(|one| one.stopped.why.as_str()).collect::<Vec<_>>(), [why], "{rule}");
    }
    let rule = "\ntest \"it\" for all (n: Int) where n != 71_113 {\n  take(n)\n}\n";
    let failed = Tests::of(&compiled(&format!("{others}{reached}{rule}"))).run(Ids::Seeded(1), None).failed;
    let why = "invariant stones.all(|stone| stone.weight != 83557) does not hold";
    assert_eq!(failed.iter().map(|one| one.stopped.why.as_str()).collect::<Vec<_>>(), [why]);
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
    let failed = Tests::of(&compiled(text)).run(Ids::Seeded(1), None).failed;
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

// So it is of a call that is refused, or that stops, for one reason of several, whatever the text of each says.
#[test]
fn a_call_that_breaks_a_test_is_reduced_as_what_ended_it() {
    let text = "
shared shelf: List[Int] = []

effect put(weight: Int, many: Int) locks shelf {
  allow anyone
  if weight > 5000 { reject \"{weight} is too much\" }
  if weight < 0 { reject \"{weight} is nothing\" }
  if weight < 700 and many > 40 { reject \"{many} are too many\" }
  shelf <- shelf + [weight / many]
}

test \"it is put\" for all (weight in -9000..9000, many in 0..100) {
  put(weight, many)
}
";
    let prog = compiled(text);
    let mut said: Vec<(String, Vec<String>)> = (1..200)
        .filter_map(|seed| Tests::of(&prog).simulate(1, seed).remove(0).broken)
        .map(|broken| (broken.stopped.why, broken.stopped.found[..2].to_vec()))
        .collect();
    said.sort();
    said.dedup();
    let with = |why: &str, weight: &str, many: &str| {
        (why.to_string(), vec![format!("with weight = {weight}"), format!("with many = {many}")])
    };
    assert_eq!(
        said,
        [
            with("put failed: unavailable", "0", "0"),
            with("put was refused: reject \"-1 is nothing\"", "-1", "0"),
            with("put was refused: reject \"41 are too many\"", "0", "41"),
            with("put was refused: reject \"5001 is too much\"", "5001", "0"),
        ]
    );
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
        ("(n: Int) where n > 5 and n < 5", 1, "this holds of none of the values chosen in 100000 tries"),
        ("(n in 5..5)", 1, "a list or a range here was empty in each of 100000 tries"),
        ("(n in 0..3) where 10 / n > 0", 1, "division by zero"),
    ] {
        let failed = Tests::of(&compiled(&format!("test \"it\" for all {header} {{ expect 1 > 0 }}")))
            .run(Ids::Seeded(1), None)
            .failed;
        let said: Vec<_> = failed.iter().map(|one| (one.stopped.span.line, one.stopped.why.as_str())).collect();
        assert_eq!(said, [(line, why)], "{header}");
    }
}

// A `where` that few values are of leaves some seeds with none, and the test is run with those of the others; that it
// leaves out most of them is known.
#[test]
fn a_where_that_leaves_out_most_of_the_values_is_said() {
    let rare = compiled("test \"rare\" for all (a: Id, n in 0..2000) where n == 1999 {\n  expect n == 1999\n}\n");
    let ran = Tests::of(&rare).run(Ids::Seeded(1), None);
    assert_eq!(ran.failed, []);
    let [narrow] = ran.narrow.as_slice() else { panic!("{:?}", ran.narrow) };
    assert_eq!((narrow.test.as_str(), narrow.span.line, narrow.span.col), ("rare", 1, 51));
    assert!(narrow.kept > 10 && narrow.kept * 10 < narrow.made, "{narrow:?}");
    assert!(Tests::of(&rare).simulate(100, 1)[0].narrow.is_some());

    let wide = compiled("test \"wide\" for all (n: Int, m: Int) where n != m {\n  expect n != m\n}\n");
    assert_eq!(Tests::of(&wide).run(Ids::Seeded(1), Some(7)).narrow, []);
}

// What broke a test can be put in a test of its own: each value is said as a program writes it, and is the same one there.
#[test]
fn a_value_is_said_as_a_program_writes_it() {
    const KINDS: [&str; 20] = [
        "Int",
        "u8",
        "Decimal",
        "Float",
        "Text",
        "Duration",
        "Date",
        "TimeOfDay",
        "Zone",
        "Bytes",
        "Money[eur]",
        "Option[Option[Text]]",
        "Result[Int, Text]",
        "Set[Date]",
        "Map[Text, List[Int]]",
        "Map[Date, TimeOfDay]",
        "(Int, Float, Bool)",
        "Shape",
        "Crate",
        "Page[Shape]",
    ];
    let shapes = "enum Shape { Dot, Circle(Int), Group(List[Shape]) }
record Crate { label: Text, sides: (Int, Int), inside: Option[Shape], prices: Map[Text, Money[usd]] }
record Page[T] { rows: List[T], next: Option[Int] }
";
    // Which values break the test is as chance has it, so that what is left of each has a part of every form.
    for kind in KINDS {
        let mut written = String::new();
        for digit in 0..5 {
            let rule = format!("not Json.write(value).bytes().sha256().hex().starts_with(\"{digit:x}\")");
            let text = format!("{shapes}test \"it\" for all (value: {kind}) {{\n  expect {rule}\n}}\n");
            for broken in Tests::of(&compiled(&text)).run(Ids::Seeded(1), None).failed {
                let said = broken.stopped.found.iter().find_map(|line| line.strip_prefix("with value = "));
                let said = said.expect("the value is said");
                let _ = writeln!(written, "  let value_{digit}: {kind} = {said}");
                let _ = writeln!(
                    written,
                    "  expect {}",
                    rule.replace("value", &format!("value_{digit}")).replacen("not ", "", 1)
                );
            }
        }
        assert!(!written.is_empty(), "{kind}: {written}");
        holds(&format!("{shapes}test \"{kind}\" {{\n{written}}}\n"), 1);
    }
}
