//! `for each (n in [1, 4])`, whose every value a test is run with and a bench is measured with (docs/design/tests.md),
//! and what a bench comes to: each turn of the lines it measures starts from what the lines before them left, and is the
//! work of the program alone.

use skelpy_core::check::program::Program;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_runtime::disk::DiskTree;
use skelpy_runtime::world::{Cost, Failed, Ids, Measured, Tests};
use std::sync::Arc;
use std::time::Duration;

fn compiled(text: &str) -> Arc<Program> {
    let tree = DiskTree::new(std::env::temp_dir());
    let read = resolve_program(&read_source(text), &tree, "app.sky", false).0;
    Arc::new(read.unwrap_or_else(|mistake| panic!("{mistake:?}")))
}

// Why the one test of a program stops, with what was found, as it is run.
fn stops(text: &str) -> (String, Vec<String>) {
    let mut failed = Tests::of(&compiled(text)).run(Ids::Seeded(1), None).failed;
    assert_eq!(failed.len(), 1, "{failed:?}");
    let Failed { stopped, .. } = failed.remove(0);
    (stopped.why, stopped.found)
}

// What the benches of a program come to, each measured for no longer than it takes to know its steps.
fn measured(text: &str) -> Vec<Measured> {
    let tests = Tests::of(&compiled(text));
    let found = tests.measure(Duration::ZERO);
    assert_eq!(found.len(), tests.measures());
    found
}

fn costs(text: &str) -> Vec<Cost> {
    measured(text).into_iter().map(|one| one.came_to.unwrap_or_else(|why| panic!("{why:?}"))).collect()
}

// Why the one bench of a program stops, with what was found.
fn bench_stops(text: &str) -> (String, Vec<String>) {
    let mut found = measured(text);
    assert_eq!(found.len(), 1, "{found:?}");
    let stopped = found.remove(0).came_to.expect_err("it stops");
    (stopped.why, stopped.found)
}

const HEAPS: &str = r#"
shared heaps: Map[Int, Int] = [:]
shared taken: List[Int] = []

invariant taken.all(|stones| stones > 0)

pure start(count: Int) -> Map[Int, Int] {
  (0..count).fold([:], |all, heap| all.with(heap, 5))
}

pure drawn(sizes: List[Int]) -> Text {
  sizes.map(|size| "o".repeat(size)).join("/")
}

effect take(heap: Int, stones: Int) -> Int locks taken {
  allow anyone
  let some(left) = heaps[heap] else { reject "there is no such heap" }
  if left < stones { reject "it has fewer stones" }
  heaps[heap] <- left - stones
  taken <- taken + [stones]
  left - stones
}
"#;

// Each value of the lists, the last going round first, and those of one list are read by the next and by the where.
#[test]
fn a_test_is_run_with_each_of_the_values() {
    let of = |header: &str, line: &str| format!("{HEAPS}\ntest \"it\" for each {header} {{ {line} }}");
    let holds = |text: &str| assert_eq!(Tests::of(&compiled(text)).run(Ids::Seeded(1), None).failed, [], "{text}");
    holds(&of("(n in [1, 4, 9], m in [n, n * 2]) where m > 1", "expect m > 1 and (m == n or m == 2 * n)"));
    // Each is a run of its own, from the start of the program.
    holds(&of("(stones in 1..6)", "heaps = start(3)  let left = take(1, stones) as anna  expect left == 5 - stones"));
    // The first that breaks it is said, by its values, whatever the others are.
    let (why, found) = stops(&of("(n in 0..100, m in [n, n + 1])", "expect n + m < 13"));
    assert_eq!(why, "expected n + m < 13");
    assert_eq!(found[..2], ["with n = 6", "with m = 7"], "{found:?}");
    let (why, found) = stops(&of("(sizes in [[], [2], [3, 1]])", "expect drawn(sizes).length() < 5"));
    assert_eq!(why, "expected drawn(sizes).length() < 5");
    assert_eq!(found[0], "with sizes = [3, 1]", "{found:?}");
    // A table names what a row holds, for the lines of the test and for the lists after it, and a row is said whole.
    let table = "((stones, left) in [(1, 4), (5, 0)], (times, _) in [(stones, left), (2, stones)]) where times != left";
    holds(&of(table, "heaps = start(3)  let all = take(1, stones) as anna  expect all == left and times * stones > 0"));
    let (_, found) = stops(&of("((stones, left) in [(1, 4), (2, 4)])", "expect stones + left == 5"));
    assert_eq!(found[0], "with (stones, left) = (2, 4)", "{found:?}");
    let (_, found) = stops(&of("((n, m) in [(4, 2), (3, 0)], k in [n / m])", "expect k + n + m > 0"));
    assert_eq!(found, ["with (n, m) = (3, 0)"]);
}

#[test]
fn a_test_of_no_value_or_of_too_many_stops() {
    let of = |header: &str| stops(&format!("{HEAPS}\ntest \"it\" for each {header} {{ expect n < 0 }}"));
    assert_eq!(of("(n in 5..5)"), ("a list or a range here is empty, so nothing is tried".into(), vec![]));
    let (why, _) = of("(n in 1..5) where n > 9");
    assert_eq!(why, "this holds of none of the values, so nothing is tried");
    // The lists are gone through, and those a where leaves out are too.
    let more = "for each goes through 100000 values at most, and here are more";
    for header in ["(n in 0..1_000_000)", "(n in 0..1_000, m in 0..1_000) where n + m > 3_000"] {
        let (why, found) = of(header);
        assert_eq!(why, more, "{header}");
        assert_eq!(found, ["help: for all chooses some of the values instead of going through every one"]);
    }
    // One that cannot be worked out is said with those before it.
    for header in ["for each (n in [4, 2, 0], m in [8 / n], i in [1])", "for all (n in [0], m in [8 / n], i in [1])"] {
        let found = stops(&format!("{HEAPS}\ntest \"it\" {header} {{ expect n + i < m }}"));
        assert_eq!(found, ("division by zero".into(), vec!["with n = 0".into()]), "{header}");
    }
    let (_, found) = of("(n in [4, 0], m in [n]) where 8 / m > 1");
    assert_eq!(found, ["with n = 0", "with m = 0"]);
}

// A simulation takes them in turn, the first with the seed 1, so as many runs as there are values try every one.
#[test]
fn a_simulation_takes_the_values_in_turn() {
    let prog = compiled(&format!("{HEAPS}\ntest \"it\" for each (n in 0..7) {{ expect n < 5 }}"));
    let tests = Tests::of(&prog);
    let broken = |runs: u32, from: u32| tests.simulate(runs, from).remove(0).broken;
    assert_eq!(broken(5, 1), None);
    let found = broken(20, 1).expect("the sixth breaks it");
    assert_eq!((found.seed, &found.stopped.found[0]), (6, &"with n = 5".to_string()));
    assert_eq!(broken(1, 13).expect("the same").stopped.found[0], "with n = 5");
    assert_eq!(tests.simulate_cluster(20, 1, 3).expect("it is placed").remove(0).broken.expect("too").seed, 6);
}

// What a turn takes away is there again at the next: the heap has the stones of one turn alone.
#[test]
fn each_turn_starts_from_the_same_state() {
    let text = format!(
        "{HEAPS}
bench \"a heap is emptied\" for each (count in [4, 4_000]) {{
  heaps = start(count)
  take(2, 1) as anna
  measure {{ take(3, 5) as anna }}
  expect heaps[3] == some(0) and taken == [1, 5]
}}"
    );
    let tests = Tests::of(&compiled(&text));
    let found = tests.measure(Duration::from_millis(20));
    let with: Vec<_> = found.iter().map(|one| (one.bench.as_str(), one.with.clone())).collect();
    let one = |count: &str| ("a heap is emptied", vec![("count".to_string(), count.to_string())]);
    assert_eq!(with, [one("4"), one("4000")]);
    for measured in found {
        let cost = measured.came_to.expect("it holds");
        assert!(cost.turns >= 5, "{cost:?}");
        assert!(cost.range.0 <= cost.median && cost.median <= cost.range.1 && cost.range.0 > 0.0, "{cost:?}");
    }
}

// The steps and the bytes are the work of the lines measured, the same each time: not what sets them up, nor the
// invariants held between the lines of a test, nor what a map or a list held before.
#[test]
fn the_cost_of_a_bench_is_of_its_lines_alone() {
    let of = |lines: &str| costs(&format!("{HEAPS}\nbench \"it\" {{ {lines} }}")).remove(0);
    let least = of("measure { 1 + 1 }");
    assert_eq!((least.steps, least.logged), (1, 0));
    assert_eq!(of("heaps = start(500)  measure { 1 + 1 }").steps, 1);
    assert_eq!(of("let text = drawn([3, 1])  measure { 1 + 1 }").steps, 1);
    let long = of("measure { drawn((0..200).map(|n| n % 7)) }");
    assert!(long.steps > 400, "{long:?}");
    assert_eq!(of("measure { drawn((0..200).map(|n| n % 7)) }").steps, long.steps);
    let small = of("heaps = start(4)  measure { take(3, 1) as anna }");
    let large = of("heaps = start(4_000)  measure { take(3, 1) as anna }");
    assert!(small.logged > 100 && small.logged == large.logged, "{small:?} {large:?}");
    assert!(large.steps < small.steps * 4, "{small:?} {large:?}");
    let two = of("heaps = start(4)  measure { take(3, 1) as anna  at 1.min { take(2, 1) as anna } }");
    assert!(two.logged > small.logged * 3 / 2 && two.logged < small.logged * 3, "{small:?} {two:?}");
}

#[test]
fn a_bench_that_does_not_hold_stops_as_a_test_does() {
    let of = |lines: &str| bench_stops(&format!("{HEAPS}\nbench \"it\" for each (n in [6]) {{ {lines} }}"));
    let start = "heaps = start(4)";
    let (why, found) = of(&format!("{start}  measure {{ take(3, 1) as anna }}  expect heaps[3] == some(5)"));
    assert_eq!(why, "expected heaps[3] == some(5)");
    assert_eq!(found[0], "with n = 6", "{found:?}");
    // A call that is refused is said after the block, as it is in a test.
    let (why, _) = of(&format!("{start}  measure {{ take(3, n) as anna }}"));
    assert_eq!(why, "take was refused: reject \"it has fewer stones\"");
    let refused = format!("{start}  measure {{ take(3, n) as anna }}  expect reject \"it has fewer stones\"");
    let bench = format!("{HEAPS}\nbench \"it\" for each (n in [6]) {{ {refused} }}");
    assert_eq!(costs(&bench)[0].logged, 0);
    // Its lines before the block are a test's, and so are its values.
    assert_eq!(of("expect n == 5  measure { n + 1 }").0, "expected n == 5");
    assert_eq!(
        of("heaps = [1: 0]  take(1, 0) as anna  measure { n + 1 }").0.split(',').next(),
        Some("invariant taken.all(|stones| stones > 0) does not hold")
    );
    let (why, found) = bench_stops(
        &format!("{HEAPS}\nbench \"it\" for each (n in [6, 0]) {{ measure {{ 6 / n }} }}").replace("[6, 0]", "[0]"),
    );
    assert_eq!((why.as_str(), found[0].as_str()), ("division by zero", "with n = 0"));
}
