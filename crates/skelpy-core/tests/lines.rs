//! The mistakes of lines that give a value (docs/errors.md#pure-lines): each is said once, where it is, with what to
//! write, and what is written so compiles. Beside each is a program near it that is no mistake.

use skelpy_core::check::program::Program;
use skelpy_core::errors::{CompileError, Replace};
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::package::read::resolve_program;
use skelpy_core::package::{Failure, MapTree};
use skelpy_core::value::Value;

// The program of these files, the first of them its entry.
fn files(texts: &[(&str, &str)]) -> Result<Program, CompileError> {
    let manifest = ("sky.json", r#"{ "name": "s", "version": "0.1.0", "main": "s.sky" }"#);
    let files = [manifest].iter().chain(texts).map(|(path, text)| (path.to_string(), text.to_string())).collect();
    let tree = MapTree { files, ..MapTree::default() };
    let (entry, text) = texts[0];
    resolve_program(text, &tree, entry, false).0.map_err(|failure| match failure {
        Failure::Mistake(err) => err,
        Failure::Said(why) => panic!("{why}"),
    })
}

// What is wrong with a program that does not compile.
fn refused(texts: &[(&str, &str)]) -> CompileError {
    match files(texts) {
        Ok(_) => panic!("it compiles: {texts:?}"),
        Err(err) => err,
    }
}

// Each mistake of a program, `line:column: what`, and what it says to do.
fn mistakes(text: &str) -> Vec<(String, String)> {
    let Err(err) = files(&[("s.sky", text)]) else { return Vec::new() };
    let all = err.into_each();
    all.into_iter()
        .map(|one| (format!("{}:{}: {}", one.span.line, one.span.col, one.reason), one.help.unwrap_or_default()))
        .collect()
}

// One mistake of a program, and nothing wrong with the one near it.
#[track_caller]
fn wrong_and_right(wrong: &str, says: &str, help: &str, right: &str) {
    assert_eq!(mistakes(wrong), [(says.to_string(), help.to_string())], "{wrong}");
    assert_eq!(mistakes(right), [], "{right}");
}

#[test]
fn a_declaration_starts_a_line_of_its_own() {
    let help = "what comes after it starts a line of its own";
    wrong_and_right(
        "shared stock = 0 shared sold = 0\n",
        "1:18: expected the end of the line, found shared",
        help,
        "shared stock = 0\nshared sold = 0\n",
    );
    wrong_and_right(
        "pure one() -> Int { 1 } export pure two() -> Int { 2 }\n",
        "1:25: expected the end of the line, found export",
        help,
        "pure one() -> Int { 1 }\nexport pure two() -> Int { 2 }\n",
    );
    // Each is said, and what is on the line is read still: nothing else is wrong with it.
    let three = "pure one() -> Int { 1 } pure two() -> Int { one() } pure three() -> Int { two() }\n";
    let said: Vec<String> = mistakes(three).into_iter().map(|(said, _)| said).collect();
    assert_eq!(
        said,
        ["1:25: expected the end of the line, found pure", "1:53: expected the end of the line, found pure"]
    );
    // So does each line of the setup of a view.
    let tag = "<skelpy setup>\n  props(n: Int) own open = false\n</skelpy>\n<template>\n  <b>{n}</b>\n</template>\n";
    let err = refused(&[("s.sky", "shared n = 0\n"), ("Tag.skyview", tag)]);
    assert_eq!((err.span.line, err.span.col, &*err.reason), (2, 17, "expected the end of the line, found own"));
    assert_eq!(err.help.as_deref(), Some(help));
}

#[test]
fn a_minus_doubled_at_the_end_of_a_line_is_no_operator_of_the_line_after() {
    wrong_and_right(
        "pure f(n: Int) -> Int {\n  var i = n\n  i--\n  i\n}",
        "3:4: -- goes on with nothing on its line",
        "a var is written again whole, n = n - 1, and a shared value too, n <- n - 1",
        "pure f(n: Int) -> Int {\n  var i = n\n  i = i - 1\n  i - -1 -\n  1\n}",
    );
    assert_eq!(mistakes("pure f(n: Int) -> Int { var i = n  while i > 0 { i-- }  i }").len(), 1);
}

#[test]
fn a_name_that_ends_lines_that_give_nothing_is_read_by_nothing() {
    wrong_and_right(
        "pure f(xs: List[Int]) -> Int {\n  var sum = 0\n  for x in xs {\n    let sum = sum + x\n  }\n  sum\n}",
        "4:5: nothing reads this let, as these lines end with it",
        "sum = sum + x changes the var of the lines around these",
        "pure f(xs: List[Int]) -> Int {\n  var sum = 0\n  for x in xs {\n    sum = sum + x\n  }\n  sum\n}",
    );
    // One whose value may end the pure, or the loop, does something.
    wrong_and_right(
        "pure f(xs: List[Int]) -> Int {\n  for x in xs {\n    if x > 1 { var y = x }\n  }\n  2\n}",
        "3:16: nothing reads this var, as these lines end with it",
        "y ends with these lines: for one after them to read it, name it with var before them, and here y = x",
        "pure f(xs: List[Int]) -> Int {\n  for x in xs {\n    let y = if x > 1 { return x } else { x }\n  }\n  2\n}",
    );
    let says = mistakes("pure f(xs: List[(Int, Int)]) -> Int {\n  for x in xs { let (a, b) = x }\n  2\n}");
    let help = "take it out, or put each in a var of the lines around these: left = pair.0";
    assert_eq!(says, [("2:17: nothing reads this let, as these lines end with it".to_string(), help.to_string())]);
    // A block that gives a value ends with none.
    let says = mistakes("pure f(x: (Int, Int)) -> Int {\n  let (a, b) = x\n}");
    assert_eq!(says[0].0, "2:3: the last line gives the value, and a let gives none");
    let says = mistakes("pure f(n: Int) -> Int {\n  let m = n\n}");
    assert_eq!(says[0].0, "2:3: the last line gives the value, and a let gives none");
}

#[test]
fn a_line_after_one_whose_value_never_comes_back_is_not_reached() {
    let help = "each way through line 2 leaves these lines: take this one out, or put it before";
    wrong_and_right(
        "pure f(b: Bool) -> Int {\n  let x = if b { return 1 } else { return 2 }\n  3\n}",
        "3:3: this line is never reached",
        help,
        "pure f(b: Bool) -> Int {\n  let x = if b { return 1 } else { 2 }\n  3\n}",
    );
    wrong_and_right(
        "pure f(xs: List[Int]) -> Int {\n  for x in xs { if x > 1 { break } else { continue }\n    return x }\n  3\n}",
        "3:5: this line is never reached",
        help,
        "pure f(xs: List[Int]) -> Int {\n  for x in xs { if x > 1 { break }\n    return x }\n  3\n}",
    );
}

#[test]
fn a_name_that_is_no_var_is_a_slip_of_the_nearest() {
    let text = "pure f(xs: List[Int]) -> Int {\n  var total = 0\n  for x in xs { totl = total + x }\n  total\n}";
    let err = refused(&[("s.sky", text)]);
    assert_eq!(err.to_string(), "3:17: totl is not a var, and only a var is changed");
    assert_eq!(err.help.as_deref(), Some("did you mean `total`?"));
    assert!(matches!(&err.replace[..], [Replace::Text { old, text, .. }] if old == "totl" && text == "total"));
    // One that is bound, and no `var`, is no slip.
    let err = refused(&[("s.sky", "pure f(n: Int) -> Int {\n  var m = 0\n  n = 1\n  m\n}")]);
    assert_eq!((err.reason.as_str(), err.replace.len()), ("n is not a var, and only a var is changed", 0));
}

#[test]
fn a_value_that_changes_nothing_says_how_it_is_kept() {
    let nothing = "3:3: a value on a line of its own does nothing here";
    for (line, help) in [
        ("m.with(\"a\", 2)", "m = m.with(\"a\", 2)"),
        ("m.length()", "name it with let, or make it the last line, which is what these lines give"),
    ] {
        let text = |line: &str| {
            format!("pure f(given: Map[Text, Int]) -> Map[Text, Int] {{\n  var m = given\n  {line}\n  m\n}}")
        };
        wrong_and_right(&text(line), nothing, help, &text("m = m.with(\"a\", 2)"));
    }
    let text = |line: &str| format!("pure f(given: List[Int]) -> List[Int] {{\n  var m = given\n  {line}\n  m\n}}");
    wrong_and_right(&text("m.push(3)"), nothing, "m = m + [3]", &text("m = m + [3]"));
}

#[test]
fn a_part_of_a_var_is_written_whole() {
    let list = |line: &str| format!("pure f(xs: List[Int]) -> List[Int] {{\n  var m = xs\n  {line}\n  m\n}}");
    let map = |line: &str| format!("pure f(xs: Map[Text, Int]) -> Map[Text, Int] {{\n  var m = xs\n  {line}\n  m\n}}");
    // What the help says to write, `value` for what is put there, compiles.
    assert_eq!(mistakes(&list("m[0] = 7"))[0].1, "m = m.with(0, value)");
    assert_eq!(mistakes(&list("m = m.with(0, 7)")), []);
    assert_eq!(mistakes(&map("m[\"tea\"] = 7"))[0].1, "m = m.with(\"tea\", value)");
    assert_eq!(mistakes(&map("m = m.with(\"tea\", 7)")), []);
}

#[test]
fn a_name_after_a_number_on_its_line_is_said_to_be_read_as_a_currency() {
    wrong_and_right(
        "pure f(n: Int) -> Int { let cut = n / 2 cut * cut }",
        "1:39: cut after a value on its line is a currency, and 2 cut an amount of it",
        "start a line of its own with cut",
        "pure f(n: Int) -> Int { let cut = n / 2\n  cut * cut }",
    );
}

#[test]
fn what_another_language_writes_in_the_lines_of_a_pure_is_said_with_what_is_written_here() {
    let filter = |of: &str| format!("pure f(xs: List[Int]) -> List[Int] {{ xs.filter({of}) }}");
    let between = "1:48: a function is written with what it is given between bars";
    for other in ["fn(x) { x > 1 }", "lambda x: x > 1", "{ x in x > 1 }", "{ x -> x > 1 }"] {
        wrong_and_right(&filter(other), between, "|x| x + 1", &filter("|x| x > 1"));
    }
    wrong_and_right(
        "pure f(n: Int) -> Int {\n  if n > 1 { return 1 }\n  elif n > 0 { return 2 }\n  3\n}",
        "3:3: expected else if, found elif",
        "if a { 1 } else if b { 2 } else { 3 }",
        "pure f(n: Int) -> Int {\n  if n > 1 { return 1 }\n  else if n > 0 { return 2 }\n  3\n}",
    );
    wrong_and_right(
        "pure f(n: Option[Int]) -> Int {\n  if let some(x) = n { return x }\n  3\n}",
        "2:6: a condition names what it finds with is some",
        "if rows[id] is some(row) { ... }",
        "pure f(n: Option[Int]) -> Int {\n  if n is some(x) { return x }\n  3\n}",
    );
    wrong_and_right(
        "pure f(xs: List[Int]) -> Option[Bool] { xs.first()?  true }",
        "1:51: a value follows a ? on its line",
        "what comes after it starts a line of its own",
        "pure f(xs: List[Int]) -> Option[Bool] { xs.first()? > 1\n}",
    );
    assert_eq!(
        mistakes("pure f(b: Bool) -> Int { b ? 1 : 2 }")[0].1,
        "one of two values is an if: if a { 1 } else { 2 }"
    );
}

#[test]
fn the_kind_of_a_function_starts_with_pure() {
    let text = "pure f(xs: List[Int], g: (Int) -> Int) -> Int { xs.sum(|x| g(x)) }";
    let err = refused(&[("s.sky", text)]);
    assert_eq!(err.reason, "the kind of a function starts with pure");
    assert!(matches!(&err.replace[..], [Replace::Text { old, text, .. }] if old == "(" && text == "pure("));
    assert_eq!(mistakes(&text.replace("(Int) -> Int)", "pure(Int) -> Int)")), []);
    // A tuple is one still.
    assert_eq!(mistakes("pure f(g: (Int, Int)) -> Int { g.0 }"), []);
}

#[test]
fn an_effect_and_a_test_have_no_lines_of_a_pure() {
    let help = "let names a value; one that changes as it is worked out is a var of a pure, which is called here";
    let right = "effect e() { allow anyone\n  let n = 1 }\ntest \"t\" { let n = 1\n  expect n == 1 }";
    wrong_and_right(
        "effect e() {\n  allow anyone\n  var n = 1\n}",
        "3:3: an effect has no var, and a pure does",
        help,
        right,
    );
    wrong_and_right("test \"t\" {\n  var n = 1\n}", "2:3: a test has no var, and a pure does", help, right);
}

#[test]
fn a_return_ends_an_effect_and_says_what_it_gives() {
    let shelves = "shared left = 3\nenum Why { NoShelf, Full(Int) }\n";
    let effect = |header: &str, body: &str| format!("{shelves}effect store{header} {{\n  allow anyone\n  {body}\n}}");
    let fails = "(boxes: Int, of: Option[Int]) -> Result[Int, Why]";
    // In a branch, in the else of a let, in the lines of a value, and in a for.
    let right = [
        effect(fails, "if boxes > left { return err(Full(left)) }\n  left <- left - boxes\n  ok(left)"),
        effect(fails, "let some(n) = of else { return err(NoShelf) }\n  ok(n)"),
        effect(fails, "let n = if of is some(n) { n } else { return err(NoShelf) }\n  ok(n)"),
        effect(fails, "for n in [boxes] limit 1 { if n > left { return err(Full(left)) } }\n  ok(1)"),
        effect(fails, "match boxes {\n    0 -> { return ok(0) }\n    _ -> { left <- left - boxes } }\n  ok(left)"),
        effect(fails, "left <- left - boxes\n  return ok(left)"),
        effect("(boxes: Int)", "if boxes == 0 { return }\n  left <- left - boxes"),
    ];
    for text in right {
        assert_eq!(mistakes(&text), [], "{text}");
    }
    let wrong = |header: &str, body: &str, says: &str, help: &str| {
        let text = effect(header, body);
        assert_eq!(mistakes(&text), [(says.to_string(), help.to_string())], "{text}");
    };
    wrong(
        fails,
        "return err(NoShelf)\n  left <- 3\n  ok(1)",
        "6:8: this line is never reached",
        "each way through line 5 leaves these lines: take this one out, or put it before",
    );
    wrong(
        "()",
        "reject \"no\"\n  left <- 3",
        "6:8: this line is never reached",
        "each way through line 5 leaves these lines: take this one out, or put it before",
    );
    wrong(fails, "return ok(\"a\")", "5:10: store returns Result[Int, Why], found Result[Text, a value]", "");
    wrong(
        fails,
        "if boxes == 0 { return }\n  ok(1)",
        "5:19: store returns Result[Int, Why], and this return gives no result",
        "say it on the line of the return: return err(...)",
    );
    wrong(
        "()",
        "let twice = |n: Int| { if n == 0 { return }\n    n * 2 }\n  left <- twice(left)",
        "5:38: a return says what it gives, on its line",
        "return 0",
    );
    // An allow says who may call, and ends nothing.
    let allow = format!("{shelves}effect a() -> Int {{\n  allow if left == 0 {{ return 1 }} else {{ true }}\n  2\n}}");
    let none = "a return ends the pure, the function, or the effect it is in, and there is none here";
    let found = [(format!("4:24: {none}"), "the last line of each branch is its value".to_string())];
    assert_eq!(mistakes(&allow), found, "{allow}");
    wrong_and_right(
        "test \"t\" {\n  return\n}",
        "2:3: a test has no return, and a pure or an effect does",
        "a test ends at its last line, and what it holds true is an expect",
        "test \"t\" { expect 1 == 1 }",
    );
}

// What an effect ends with is told to whoever calls it, and so is that it ended.
#[test]
fn a_return_tells_nothing_of_a_person() {
    let program = |body: &str| {
        format!(
            "record Note {{ id: Id, of: Id, personal text of of: Text }}\nshared notes: List[Note] = []\nshared seen = 0\n\
             effect read(id: Id) -> Int {{\n  allow anyone\n  let some(note) = notes[id] else {{ return 0 }}\n  \
             {body}\n  seen <- seen + 1\n  1\n}}"
        )
    };
    assert_eq!(mistakes(&program("let known = note.id")), []);
    for body in ["if note.text == \"a\" { return 2 }", "let n = if note.text == \"a\" { 1 } else { return 2 }"] {
        let said = mistakes(&program(body));
        assert!(said[0].0.contains("a personal condition cannot give a result"), "{body}: {said:?}");
    }
    let bare = program("if note.text == \"a\" { return }").replace(" -> Int", "").replace("return 0", "return");
    let said = mistakes(&bare.replace("\n  1\n}", "\n}"));
    assert!(said[0].0.contains("a personal condition cannot end an effect before its last line"), "{said:?}");
}

#[test]
fn a_function_makes_no_id() {
    wrong_and_right(
        "effect e() {\n  allow anyone\n  let f = |n: Int| Id.new()\n}",
        "3:20: a function makes no id",
        "let id = Id.new() before it, on a line of the effect, and let it read the id",
        "effect e() {\n  allow anyone\n  let id = Id.new()\n  let f = |n: Int| id\n}",
    );
}

#[test]
fn values_of_two_kinds_are_said_once_where_the_second_is() {
    wrong_and_right(
        "pure f(n: Int) -> Int {\n  let g = |x: Int| { if x > 1 { return true }  3 }\n  n\n}",
        "2:48: the function returns Bool, found Int",
        "",
        "pure f(n: Int) -> Int {\n  let g = |x: Int| { if x > 1 { return true }  false }\n  n\n}",
    );
    wrong_and_right(
        "pure f(b: Bool, n: Int, d: Decimal) -> Bool {\n  let v = if b { n } else { d }\n  v > 1\n}",
        "2:29: the branches of an if are Int and Decimal",
        "",
        "pure f(b: Bool, n: Int, d: Decimal) -> Bool {\n  let v = if b { 1 } else { d }\n  v > 1\n}",
    );
    wrong_and_right(
        "pure f(n: Int, d: Decimal) -> List[Int] {\n  let v = [n, d]\n  v\n}",
        "2:15: a list holds Int, found Decimal",
        "",
        "pure f(n: Int, d: Decimal) -> List[Decimal] {\n  let v = [1, d]\n  v\n}",
    );
}

#[test]
fn a_pure_given_by_name_is_held_to_its_kind_where_it_is_given() {
    let text = |of: &str| {
        format!(
            "pure large(price: {of}) -> Bool {{ price > 1 }}\npure f(xs: List[Int]) -> List[Int] {{\n  xs.filter(large)\n}}"
        )
    };
    wrong_and_right(&text("Decimal"), "3:13: price is Int here, and it says Decimal", "", &text("Int"));
}

#[test]
fn a_value_calls_no_effect() {
    let text = |pure: &str| {
        format!(
            "shared n = 0\neffect place(k: Int) -> Int {{\n  allow anyone\n  n <- k\n  k\n}}\neffect e() {{\n  allow anyone\n  {pure}\n}}"
        )
    };
    let says = "9:30: place is an effect, and a value calls none";
    let help = "let x = place(...), in the effect, on a line before the value";
    let right = text("let x = place(1)\n  let f = |k: Int| { let y = x  y + k }");
    wrong_and_right(&text("let f = |k: Int| { let y = place(k)  y }"), says, help, &right);
    let pure =
        "effect place(k: Int) -> Int {\n  allow anyone\n  k\n}\npure f(k: Int) -> Int {\n  let y = place(k)\n  y\n}";
    assert_eq!(mistakes(pure), [("6:11: place is an effect, and a value calls none".to_string(), help.to_string())]);
}

#[test]
fn a_method_of_another_kind_is_said_to_be_of_it_and_is_never_changed_for_one_near_it() {
    let text = |line: &str| format!("pure f(day: Date) -> Date {{ {line} }}");
    let err = refused(&[("s.sky", &text("day.plus_days(1)"))]);
    let help = err.help.expect("a help");
    assert_eq!(help, "a Date moves by a number of days, day + 1; plus_days is a method of Zoned");
    assert!(err.replace.is_empty());
    let err = refused(&[("s.sky", &text("day.plus_yaers(1)"))]);
    assert!(matches!(&err.replace[..], [Replace::Text { text, .. }] if text == "plus_years"));
    assert_eq!(mistakes(&text("day + 1")), []);
}

#[test]
fn a_name_that_is_not_wanted_is_not_read() {
    let sum = |body: &str| format!("pure f(xs: List[(Int, Int)]) -> Int {{ xs.sum(|(_, n)| {body}) }}");
    let help = "give what is read a name: |row| row.open";
    wrong_and_right(&sum("_"), "1:55: _ stands where a name is not wanted, and names nothing", help, &sum("n"));
}

// A name of a module is one thing and a name of the entry another, though they are spelled alike: what a module's pure
// is given is no pure of the entry.
#[test]
fn a_pure_of_the_entry_is_no_local_of_a_module() {
    let lib = "export pure keep(xs: List[Int], even: pure(Int) -> Bool) -> List[Int] { xs.filter(even) }
export pure ap(size: pure(Int) -> Int) -> Int { size(3) }
pure less(f: pure(Int, Int) -> Bool) -> Bool { f(1, 2) }
export pure below() -> Bool { less(|a, b| a < b) }";
    let entry = "import lib { ap, below, keep }
pure even(n: Int) -> Bool { n % 2 == 0 }
pure size(n: Int) -> Int { n * 100 }
pure a(n: Text) -> Text { n }
pure p(xs: List[Int]) -> (List[Int], List[Int], Int, Int, Bool) {
  (keep(xs, |n| n > 1), keep(xs, even), ap(|n| n + 1), ap(size), below())
}";
    let prog = files(&[("s.sky", entry), ("lib.sky", lib)]).unwrap_or_else(|why| panic!("{why}"));
    let code = Code::new(&prog);
    let xs = Value::List([1, 2, 3].map(Value::Int).into_iter().collect());
    let gave = Machine::new().run(&code, code.pure("p").expect("a pure"), [xs], &mut NoHooks, &NoNames);
    assert_eq!(gave.expect("a value").show(), "([2, 3], [2], 4, 300, true)");
}

#[test]
fn a_derived_value_of_a_view_that_is_a_function_is_called_as_a_local_is() {
    let entry = "export pure hold(k: pure(Int) -> Bool) -> Bool { k(3) }";
    let view = |line: &str| {
        format!(
            "<skelpy setup screen home>
  import s {{ hold }}
  import Tag
  own least = 2
  derived over = |x: Int| x > least
  derived both = hold(over) and over(4)
</skelpy>
<template><main><p s-if=\"{line}\">{{both}}</p><ul><li s-for=\"n in [1, 2]\">{{over(n)}}</li></ul><Tag :n=\"3\" /></main></template>"
        )
    };
    let tag = "<skelpy setup>\n  props(n: Int)\n  derived more = |x: Int| x + n\n</skelpy>\n<template><b>{more(1)}</b></template>";
    if let Err(why) = files(&[("s.sky", entry), ("Home.skyview", &view("over(4)")), ("Tag.skyview", tag)]) {
        panic!("{why} {:?}", why.all);
    }
    let err = refused(&[("s.sky", entry), ("Home.skyview", &view("ovr(4)")), ("Tag.skyview", tag)]);
    assert_eq!(err.reason, "unknown pure ovr");
}

#[test]
fn a_test_has_no_line_of_a_call_that_commits() {
    let with = |line: &str| {
        format!(
            "record Row {{ id: Id }}
shared rows: List[Row] = []
effect add() {{
  allow anyone
  let id = Id.new()
  rows[id] <- Row {{ id: id }}
}}
test \"t\" {{
  add()
  {line}
  expect rows.length() == 1
}}"
        )
    };
    assert_eq!(mistakes(&with("at 5.s { add() }")), []);
    for (line, says, help) in [
        (
            "tell scroll \"top\"",
            "tell cannot be in a test",
            "an effect tells the window that calls it; a test calls the effect",
        ),
        (
            "after 5.s add()",
            "after cannot be in a test",
            "an effect sends a message when it commits; a test calls the effect, and `at 5.s { ... }` goes on from then",
        ),
        ("stop add()", "stop cannot be in a test", "an effect stops what was sent; a test calls the effect"),
        (
            "forget caller",
            "forget cannot be in a test",
            "an effect forgets a person, `forget caller`; a test calls the effect",
        ),
        (
            "drop rows[rows[0].id]",
            "a test does not write rows: an effect does",
            "say what the test starts from on its first lines, rows = value, or call an effect that writes it",
        ),
    ] {
        assert_eq!(mistakes(&with(line)), [(format!("10:3: {says}"), help.to_string())], "{line}");
    }
}

// What is said of these lines of a test, after a `for all` or none.
fn said_of_lines(with: &str, lines: &str) -> (String, String) {
    let said = mistakes(&format!(
        "shared price = 0
effect bid(n: Int) -> Id locks price {{
  allow anyone
  if n <= price {{ reject \"more than {{price}}\" }}
  price <- n
  caller
}}
test \"t\"{with} {{
{lines}
}}"
    ));
    assert!(said.len() < 2, "{lines}: {said:?}");
    said.into_iter().next().unwrap_or_default()
}

// A `for`, a moment that is worked out, who calls, and how a call ended: each mistake says what to write.
#[test]
fn what_is_wrong_with_a_line_of_a_test_is_said_with_what_to_write() {
    for (with, lines) in [
        ("", "  for n in 1..4 {\n    bid(n)\n    expect price == n\n  }\n  let done = bid(9)\n  expect done == done"),
        ("", "  let who = bid(2) as anna\n  bid(3) as who\n  at (5.min + 1.s) { bid(4) }"),
        ("", "  bid(2)\n  bid(2)\n  expect reject \"more than {1 + 1}\"\n  bid(3)\n  expect done or failure busy"),
        ("", "  at once {\n    for n in [1, 2] {\n      let twice = n * 2\n      bid(twice) as anna\n    }\n  }"),
        (" for all (who: Id, n in 1 eur..5 eur, t in \"09:00\"..\"17:00\")", "  bid(1) as who\n  expect n > 0 eur"),
    ] {
        assert_eq!(said_of_lines(with, lines), Default::default(), "{lines}");
    }
    for (with, lines, says, help) in [
        (
            "",
            "  for n in [1, 2] {\n    price = n\n  }",
            "10:11: price = sets what the test starts from, and each turn of a for would set it again",
            "move it above line 9",
        ),
        (
            "",
            "  for n in [1, 2] limit 4 { bid(n) }",
            "9:19: a for of a test goes over the whole list, and takes no limit",
            "for n in [1, 2] { ... }",
        ),
        (
            "",
            "  let n = 5.min\n  at n { bid(1) }",
            "10:6: a time that is worked out is written in parentheses",
            "at (n) ...",
        ),
        ("", "  at (5) { bid(1) }", "9:7: at goes on a Duration, or until a Time or a Zoned, found Int", ""),
        (
            "",
            "  let n = 4\n  bid(1) as n",
            "10:3: n is Int, and a call is made as a person, by their Id",
            "a window has a name that nothing else in the test has, as anna",
        ),
        (
            "",
            "  let who = bid(1)\n  close session who",
            "10:3: who is a value of the test, and a window is closed by the name it was opened with",
            "session anna opens one with a name, and close session anna closes it",
        ),
        (
            "",
            "  at once { for n in [1, 2] { let who = bid(n) as anna } }",
            "9:31: who would be what each call of the for gives, and holds one value",
            "make the calls without a name, and read what they did after the block",
        ),
        (
            "",
            "  bid(1)\n  expect done",
            "10:10: unknown name done",
            "the lines after a call go on when it was done, and none says so; expect done or reject \"sold out\" is of \
             one that may be refused too",
        ),
        (
            "",
            "  bid(1)\n  expect reject \"more than 1\" or done",
            "10:31: after this or stands another way that the call may end",
            "expect done or reject \"more than 1\"",
        ),
        ("", "  bid(1)\n  expect failure bussy", "10:18: unknown failure bussy", "did you mean `busy`?"),
        (
            "",
            "  bid(1)\n  expect failure sold_out",
            "10:18: unknown failure sold_out",
            "a call fails as forbidden, busy, quota, unavailable, or too_few; one that its effect refuses is said with \
             its text, expect reject \"sold out\"",
        ),
        ("", "  bid(1)\n  expect reject 5", "10:17: a reject says why with a text", "reject \"{5}\""),
        (
            " for all (size in \"S\"..\"L\")",
            "  expect size == \"S\"",
            "8:27: a range is of numbers, amounts, dates, or times, found Text",
            "a list says each of the values, size in [\"S\", \"M\"]",
        ),
        (
            " for all (n in 1 eur..2 usd)",
            "  expect n == 1 eur",
            "8:31: a range from Money[eur] ends with Money[usd]",
            "",
        ),
        (
            " for each (n in 1 eur..3 eur)",
            "  expect n == n",
            "8:25: a range is of whole numbers, found Money[eur]",
            "a test tries some of them, for all (x in 1 eur..3 eur)",
        ),
    ] {
        assert_eq!(said_of_lines(with, lines), (says.to_string(), help.to_string()), "{lines}");
    }
}

#[test]
fn what_after_sends_is_a_call_of_an_effect_or_a_write_to_a_database() {
    let with = |sent: &str| {
        format!(
            "secret bank = http(\"https://bank.example.com\", env(\"KEY\")) keeps nothing
secret shop = postgres(env(\"SHOP\"))
effect pay(bank: secret, shop: secret, id: Id) {{
  allow anyone
  after 0.ms {sent}
}}
effect noted() {{ allow anyone }}"
        )
    };
    let written = "shop.exec(\"insert into t (a) values ($1)\", id) key id else nothing";
    assert_eq!(mistakes(&with(written)), []);
    assert_eq!(mistakes(&with("noted()")), []);
    let neither = "5:3: after runs an effect or writes to a database, and bank is neither";
    let asks = "after 0.ms send(id) key id, with effect send(id: Id, bank: secret), which asks bank";
    for (sent, says, help) in [
        ("bank.post(\"/charges\", id) key id else nothing", neither, asks),
        ("bank.post(\"/charges\", id)", neither, asks),
        (
            "shop.query(\"select 1\") key id else nothing",
            "5:3: a call writes to shop with exec once it commits, and not with shop.query",
            "after 0.ms shop.exec(\"insert into t (a) values ($1)\", a) key a else failed(a)",
        ),
        (
            "shp.exec(\"insert into t (a) values ($1)\", id) key id else nothing",
            "5:3: shp is not a module this file imports",
            "did you mean `shop`?",
        ),
        ("billing.send(id)", "5:3: billing is not a module this file imports", "import billing"),
    ] {
        assert_eq!(mistakes(&with(sent)), [(says.to_string(), help.to_string())], "{sent}");
    }
}

#[test]
fn a_slip_in_the_name_of_a_module_is_told_with_the_one_that_gives_what_is_named() {
    let orders = ("orders.sky", "export effect place(n: Int) { allow anyone }");
    let entry = |module: &str, name: &str| {
        format!("import orders\neffect ask() {{\n  allow anyone\n  after 0.ms {module}.{name}(1)\n}}")
    };
    assert!(files(&[("s.sky", &entry("orders", "place")), orders]).is_ok());
    let err = refused(&[("s.sky", &entry("orers", "place")), orders]);
    assert_eq!(err.reason, "orers is not a module this file imports");
    assert_eq!(err.help.as_deref(), Some("did you mean `orders`?"));
    assert!(matches!(&err.replace[..], [Replace::Text { old, text, .. }] if old == "orers" && text == "orders"));
}

#[test]
fn a_module_named_where_its_names_are_imported_is_told_to_read_them_alone() {
    let shades = ("shades.sky", "export pure darker(name: Text) -> Text { name + \"!\" }");
    let entry = |read: &str| format!("import shades {{ darker }}\npure first() -> Text {{ {read}(\"a\") }}");
    assert!(files(&[("s.sky", &entry("darker")), shades]).is_ok());
    let all = refused(&[("s.sky", &entry("shades.darker")), shades]).into_each();
    let unknown = all.iter().find(|one| one.reason == "unknown name shades").expect("the name is unknown");
    assert_eq!(
        unknown.help.as_deref(),
        Some(
            "this file imports darker of shades by name, and reads it by its name alone, darker; what else shades has \
             it reaches when it imports the module: import shades"
        )
    );
}

#[test]
fn an_action_that_a_component_is_given_is_called_alone() {
    let entry =
        "shared count: Int = 0\nexport effect add(n: Int) locks count {\n  allow anyone\n  count <- count + n\n}";
    let home = "<skelpy setup screen home>\n  import s { add }\n  import Pad\n</skelpy>
<template><main><Pad :n=\"2\" @pick=\"add(2)\" /></main></template>";
    let pad = |action: &str| {
        format!(
            "<skelpy setup>\n  props(n: Int, on_pick: Action)\n</skelpy>
<template><button @click=\"{action}\">{{n}}</button></template>"
        )
    };
    if let Err(why) = files(&[("s.sky", entry), ("Home.skyview", home), ("Pad.skyview", &pad("on_pick"))]) {
        panic!("{why} {:?}", why.all);
    }
    let err = refused(&[("s.sky", entry), ("Home.skyview", home), ("Pad.skyview", &pad("on_pick(n)"))]);
    assert_eq!(err.reason, "on_pick is an action that Pad is given, and it takes no value");
    assert_eq!(
        err.help.as_deref(),
        Some("call it alone, on_pick: the page that uses Pad says what is done and with what, @pick=\"choose(3)\"")
    );
    // What a component reads and is not given is said with where it is to be given.
    let reads = "<skelpy setup>\n  props(n: Int, on_pick: Action)\n</skelpy>
<template><button @click=\"on_pick\">{n + step}</button></template>";
    let err = refused(&[("s.sky", entry), ("Home.skyview", home), ("Pad.skyview", reads)]);
    assert_eq!(err.reason, "component Pad reads step, which it is not given");
    assert_eq!(err.help.as_deref(), Some("add it to the props of its setup, with its kind: props(..., step: ...)"));
}

#[test]
fn a_map_of_a_key_that_is_none_is_one_mistake() {
    // A record is no key, and that is all that is said of a map that has one for its key.
    let says = mistakes("record Spot { x: Int, y: Int }\nshared seen: Map[Spot, Int] = [:]\n");
    assert_eq!(says.len(), 1, "{says:?}");
    assert_eq!(says[0].0, "2:14: Spot is not a key");
    assert!(says[0].1.ends_with("(spot.x, spot.y)"), "{says:?}");
    // A map that holds rows is still told where rows are kept.
    let says = mistakes("record Spot { id: Id, x: Int }\nshared seen: Map[Int, Spot] = [:]\n");
    assert_eq!(says[0].0, "2:8: seen is a map, which is one value, and Spot is a row: rows are kept in a List");
}

#[test]
fn a_record_and_an_enum_put_in_order_say_what_a_program_writes() {
    let kinds = "record Tile { size: Int, name: Text }\nenum Shade { Light, Dark }\n";
    let says = |line: &str| mistakes(&format!("{kinds}{line}\n")).remove(0);
    let order = "what is put in order is a number, an amount, a time of any kind, a Text, a Bool, or a tuple of these";
    let (reason, help) = says("pure wider(a: Tile, b: Tile) -> Bool { a < b }");
    assert_eq!(reason, "3:42: cannot order Tile and Tile");
    let of_fields =
        "a record is put in order by one of its fields, a.size < b.size, and a list of them by sort_by(|x| x.size)";
    assert_eq!(help, format!("{order}; {of_fields}"));
    let (reason, help) = says("pure darker(a: Shade, b: Shade) -> Bool { a < b }");
    assert_eq!(reason, "3:45: cannot order Shade and Shade");
    let by_number =
        "an enum is put in order by a number that a match gives each tag, match shade { Light -> 0, Dark -> 1 }";
    assert_eq!(help, format!("{order}; {by_number}"));
    // Where the place says what to write, with a field of the record that can be put in order, that is all that is said.
    let (reason, help) = says("pure sorted(all: List[Tile]) -> List[Tile] { all.sort() }");
    assert_eq!(reason, "3:46: T of sort is a kind that has Ordered, and Tile has none");
    assert_eq!(help, format!("all.sort_by(|x| x.size) goes by what its function gives of each; {order}"));
    // What is written so is no mistake.
    let written = "pure wider(a: Tile, b: Tile) -> Bool { a.size < b.size }
pure rank(shade: Shade) -> Int { match shade { Light -> 0, Dark -> 1 } }
pure darker(a: Shade, b: Shade) -> Bool { rank(a) < rank(b) }
pure sorted(all: List[Tile]) -> List[Tile] { all.sort_by(|x| x.size) }";
    assert_eq!(mistakes(&format!("{kinds}{written}\n")), []);
}
