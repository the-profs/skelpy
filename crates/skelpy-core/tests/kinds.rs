//! Every kind is known before a program runs: what the checker learns of the kinds a program does not say, the edits
//! `check --fix` makes of a kind that says nothing, and what checking costs as a program grows.

use skelpy_core::check::compile::compile;
use skelpy_core::check::schema::schema_header;
use skelpy_core::errors::diagnostics::diagnostics;
use skelpy_core::syntax::parser::parse;
use std::fmt::Write;
use std::time::{Duration, Instant};

// What `skelpy check --json` says of a program of one file.
fn check(source: &str) -> String {
    let lines: Vec<String> = source.split('\n').map(str::to_string).collect();
    match parse(source, None).and_then(compile) {
        Ok(_) => "ok".to_string(),
        Err(err) => diagnostics(&err, "app.sky", &|_| Some(lines.clone())).line(),
    }
}

// A chain of shared lists, each written from the next, the last from a number: s0 <- s1, s1 <- s2, ..., s{n-1} <- [x].
fn chain(n: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        writeln!(out, "shared s{i} = []").unwrap();
    }
    for i in 0..n - 1 {
        let next = i + 1;
        writeln!(out, "effect w{i}() locks s{i} locks s{next} {{\n  allow anyone\n  s{i} <- s{next}\n}}").unwrap();
    }
    let last = n - 1;
    writeln!(out, "effect w{last}(x: Int) locks s{last} {{\n  allow anyone\n  s{last} <- [x]\n}}").unwrap();
    out
}

// A value learns its kind from the value written into it, which learns it from the next, however long the chain.
#[test]
fn a_chain_of_writes_is_followed_to_its_end() {
    assert_eq!(check(&chain(4)), "ok");
    assert_eq!(check(&chain(5)), "ok");
    assert_eq!(check(&chain(12)), "ok");
}

// One program, its effects in two orders: what an effect gives is known before any body that reads it, so what is
// written from it teaches the same kind either way.
#[test]
fn what_a_shared_value_learns_does_not_depend_on_the_order_of_the_effects() {
    let b = "effect b() -> Text {\n  allow anyone\n  \"text\"\n}\n";
    let a = "effect a() locks xs {\n  allow anyone\n  let r = b()\n  xs <- xs + [r]\n}\n";
    let before = format!("shared xs = []\n{b}{a}");
    let after = format!("shared xs = []\n{a}{b}");
    assert_eq!(check(&before), "ok");
    assert_eq!(check(&after), "ok", "the same program, its effects in the other order");
}

// The result an effect says is known to an effect declared before it, so a Text written into an Int is refused before
// the program runs, and not met when it runs.
#[test]
fn the_result_of_an_effect_declared_later_is_known() {
    let program = "shared n = 0\neffect a() locks n {\n  allow anyone\n  let r = b()\n  n <- r\n}\neffect b() -> Text {\n  allow anyone\n  \"text\"\n}\n";
    let said = check(program);
    assert!(said.contains("n is Int, found Text"), "{said}");
}

// Whoever calls an effect reads what it gives, on each way through it: the effect says that it gives something.
#[test]
fn an_effect_that_gives_a_result_says_so() {
    let wrong = |body: &str, says: &str| {
        let said = check(&format!("shared n = 0\neffect a(b: Bool) {{\n  allow anyone\n  {body}\n}}\n"));
        assert!(said.contains(says), "{body}: {said}");
    };
    wrong("\"text\"", "a gives Text, and its header says no result");
    wrong("if b { n <- 1 } else { 3 }", "a gives Int, and its header says no result");
    wrong("if b { return 3 }\n  n <- 1", "a gives Int, and its header says no result");
    wrong("if b { ok(1) } else { err(\"no\") }", "a gives Result[Int, Text], and its header says no result");
    let named = "effect a() {\n  allow anyone\n  let r = b()\n}\neffect b() {\n  allow anyone\n}\n";
    let said = check(named);
    assert!(said.contains("b gives no result"), "{said}");
}

// A shared value takes its kind from its start and from every write of its effects and tests: a test writes one by
// `xs = value` on its first lines.
#[test]
fn what_a_test_writes_says_the_kind() {
    let program = "shared xs = []\n\ntest \"t\" {\n  xs = [\"a\"]\n  expect xs == [\"a\"]\n}\n";
    assert_eq!(check(program), "ok");
}

// A result written `List` is told what its body gives, with the edit, whether or not a pure that calls it is read
// first.
#[test]
fn the_edit_of_a_bare_result_does_not_depend_on_the_order_of_the_pures() {
    let a = "pure a() -> Int { b().count(|x| x > 0) }\n";
    let b = "pure b() -> List { [1, 2] }\n";
    let before = check(&format!("{b}{a}"));
    let after = check(&format!("{a}{b}"));
    assert!(before.contains("List[Int]"), "{before}");
    assert!(after.contains("List[Int]"), "the same program, its pures in the other order: {after}");
}

// The first step of a migrate says each field it reads once: a second would hide the first.
#[test]
fn a_step_that_says_a_field_twice_is_refused() {
    let program = "record Box {\n  id: Id\n  size: Int\n}\n\nmigrate Box 1 -> 2 (id: Id, n: Int, n: Int) {\n  Box { id: id, size: n }\n}\n\nshared boxes: List[Box] = []\n";
    assert_ne!(check(program), "ok");
}

// A step reads the fields of the row it is given, also one that has the name of a pure or of a module: a program given a
// pure of that name later reads the log its steps wrote as before, and so its hash does not change.
#[test]
fn a_step_reads_a_field_that_has_the_name_of_a_pure() {
    let box_of = |pure: &str| {
        let text = format!(
            "record Box {{\n  id: Id\n  size: Int\n  all: List[Int]\n}}\n\nmigrate Box 1 -> 2 (id: Id, most: Int) {{\n  Box {{ id: id, big: most, all: [1, 9].filter(|one| one > most) }}\n}}\n\nmigrate Box 2 -> 3 {{\n  Box {{ id: id, size: big, all: all }}\n}}\n\nshared boxes: List[Box] = []\n\npure {pure}(n: Int) -> Int {{ n }}\n"
        );
        parse(&text, None).and_then(compile).unwrap_or_else(|why| panic!("{why}\n{text}"))
    };
    let hash = |pure: &str| schema_header(&box_of(pure))[0].hash.clone();
    assert!(hash("other").starts_with("3:"));
    for pure in ["most", "big", "all"] {
        assert_eq!(hash(pure), hash("other"), "a pure named {pure}");
    }
}

// A query reads its rows as the record it names, so a column of its select that is not a field, and a field no column
// gives, are refused before the program runs.
#[test]
fn a_query_whose_columns_are_not_the_fields_of_its_record_is_refused() {
    let program = "record Item {\n  id: Id\n  label: Text\n}\nsecret shop = connect(\"memory://shop\")\neffect find(shop: secret, label: Text) -> List[Item] {\n  allow anyone\n  shop.query[Item](\"select id, name from items where label = $1\", label)\n}\n";
    assert_ne!(check(program), "ok");
}

fn many(n: usize, open: usize) -> String {
    let mut out = String::new();
    for i in 0..n {
        if i < open {
            writeln!(out, "shared s{i} = []").unwrap();
        } else {
            writeln!(out, "shared s{i}: List[Int] = []").unwrap();
        }
    }
    for i in 0..n {
        writeln!(out, "effect w{i}(x: Int) locks s{i} {{\n  allow anyone\n  s{i} <- s{i} + [x]\n}}").unwrap();
    }
    out
}

fn timed(source: &str) -> Duration {
    let mut best = Duration::MAX;
    for _ in 0..3 {
        let started = Instant::now();
        assert_eq!(check(source), "ok");
        best = best.min(started.elapsed());
    }
    best
}

// That checking one program takes at most so many times what checking another does. Each is timed again until it holds,
// one after the other, so what else the machine does meanwhile falls on both, and one slow run says nothing.
fn holds_to(few: &str, many: &str, times: f64) {
    let (mut least, mut most) = (Duration::MAX, Duration::MAX);
    for _ in 0..20 {
        least = least.min(timed(few));
        most = most.min(timed(many));
        if most.as_secs_f64() < least.as_secs_f64() * times {
            return;
        }
    }
    panic!("the one takes {least:?} and the other {most:?}, over {times} times it");
}

// Only the bodies that write a value whose kind is open are read again to learn it: one such value among 600 costs
// about nothing.
#[test]
fn one_open_shared_value_does_not_read_the_whole_program_again() {
    holds_to(&many(600, 0), &many(600, 1), 1.3);
}

// A body reads the shared state where the checker keeps it, and is never given a copy of it, so checking grows with
// the program and not with its square.
#[test]
fn check_grows_with_the_program_not_its_square() {
    holds_to(&many(400, 0), &many(1600, 0), 6.0);
}

// A kind that says nothing inside a result, `Option[List]`, is written as the body gives it.
#[test]
fn a_bare_kind_inside_a_result_is_written_as_the_body_gives() {
    let said = check("pure a() -> Option[List] { some([1]) }\n");
    assert!(said.contains("Option[List[Int]]") && said.contains("\"fix\""), "{said}");
}

// A value written from itself, `xs <- [xs]`, has no kind any value could have: learning it ends, and it is told to say
// its kind.
#[test]
fn a_value_written_from_itself_is_told_to_say_its_kind() {
    let program = "shared xs = []\neffect grow() locks xs {\n  allow anyone\n  xs <- [xs]\n}\n";
    let said = check(program);
    assert!(said.contains("nothing says what xs holds: what is written into it does not say what it holds"), "{said}");
    // Nor is one that is in a tuple, an entry, or an option of itself, and saying so takes no time.
    for (start, written) in
        [("[]", "[(xs, 1)]"), ("[:]", "[\"a\": xs]"), ("none", "some(xs)"), ("[]", "[[\"a\": (xs, xs)]]")]
    {
        let program =
            format!("shared xs = {start}\neffect grow() locks xs {{\n  allow anyone\n  xs <- {written}\n}}\n");
        let began = Instant::now();
        let said = check(&program);
        assert!(said.contains("nothing says what xs holds"), "{said}");
        assert!(began.elapsed() < Duration::from_secs(2), "{written}: {:?}", began.elapsed());
    }
}

// A field the select gives no column for is refused, unless it is an Option, which a row may leave out.
#[test]
fn a_query_that_selects_no_column_for_a_field_is_refused() {
    let record =
        "record Item {\n  id: Id\n  label: Text\n  note: Option[Text]\n}\nsecret shop = connect(\"memory://shop\")\n";
    let missing = format!(
        "{record}effect find(shop: secret) -> List[Item] {{\n  allow anyone\n  shop.query[Item](\"select id from items\")\n}}\n"
    );
    assert!(check(&missing).contains("the query selects no column label, which Item asks for"));
    let optional = format!(
        "{record}effect find(shop: secret) -> List[Item] {{\n  allow anyone\n  shop.query[Item](\"select id, label  from items\")\n}}\n"
    );
    assert_eq!(check(&optional), "ok");
}
