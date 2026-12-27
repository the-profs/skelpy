//! Pures that compute (docs/design/computing.md): the lines of a block, `var`s and loops, ranges, functions as values,
//! and recursion, each held against what Rust gives of the same; and the bounds of what they take.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoHooks, NoNames, Stop};
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::Value;
use skelpy_core::value::number::Decimal;

fn program(text: &str) -> Result<Program, String> {
    parse(text, None).and_then(compile).map_err(|mistake| {
        std::iter::once(&mistake).chain(&mistake.all).map(ToString::to_string).collect::<Vec<_>>().join("\n")
    })
}

// What the pure `p` of a program gives of these values, shown: on a thread with the stack that one of a server has, as
// what is nested deep takes more than a test's in a build that is not optimised.
fn gives(text: &str, args: &[Value]) -> String {
    let given = || {
        let prog = program(text).unwrap_or_else(|why| panic!("{why}\n{text}"));
        let code = Code::new(&prog);
        let func = code.pure("p").expect("the pure p");
        match Machine::new().run(&code, func, args.iter().cloned(), &mut NoHooks, &NoNames) {
            Ok(value) => value.show(),
            Err(why) => format!("{why:?}"),
        }
    };
    std::thread::scope(|scope| {
        let on = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, given).expect("a thread");
        on.join().unwrap_or_else(|why| std::panic::resume_unwind(why))
    })
}

fn ints(items: &[i64]) -> Value {
    Value::List(items.iter().copied().map(Value::Int).collect())
}

#[test]
fn lines_name_what_they_work_out_and_the_last_is_what_they_give() {
    let text = "pure p(a: Int) -> Int {
  let twice = a * 2
  let more = if twice > 0 {
    let one = twice + 1
    one * one
  } else { 0 }
  if a > 3 { let b = more - a  b } else { more }
}";
    assert_eq!(gives(text, &[Value::Int(4)]), "77");
    assert_eq!(gives(text, &[Value::Int(1)]), "9");
}

// An `if` or a `match` that starts a line is a value like any other: an operator after its last brace, or at the start
// of the next line, is of the whole of it, however many `else if` it has and whatever its branches hold.
#[test]
fn an_if_that_starts_a_line_goes_on_as_a_value_does() {
    let sum = |text: &str, all: &str| {
        let text = format!("pure p(a: Int) -> Int {{\n{text}\n}}");
        let given = [1, 2, 3].map(|a| gives(&text, &[Value::Int(a)]));
        assert_eq!(given.join(" "), all, "{text}");
    };
    sum("if a == 1 { 10 } else if a == 2 { 20 } else { 30 } + 4", "14 24 34");
    sum("if a == 1 { 10 } else if a == 2 { 20 } else { 30 }\n  + 4", "14 24 34");
    sum("if a == 1 { 10 } else if a == 2 { let b = 19  b + 1 } else { 30 } * 2\n  - 4", "16 36 56");
    sum("match a { 1 -> 10, 2 -> 20, _ -> 30 }\n  + 4", "14 24 34");
    sum("match a {\n  1 -> { let b = 9  b + 1 }\n  2 -> 20\n  _ -> 30\n} + 4", "14 24 34");
    // A line that starts with `|` and a name is a function, and one with a space after it goes on.
    let or = "if a == 1 { 8 } else { 16 }\n  | a";
    sum(or, "9 18 19");
    sum("let f = if a > 0 {\n  let c = a\n  |b: Int| b + c\n} else { |b: Int| b }\nf(2)", "3 4 5");
}

#[test]
fn a_loop_changes_a_var_until_it_ends() {
    let text = "pure p(n: Int) -> Int {
  var a = 0
  var b = 1
  for i in 0..n {
    let next = a + b
    a = b
    b = next
  }
  a
}";
    assert_eq!(gives(text, &[Value::Int(50)]), "12586269025");
    let text = "pure p(a: Int, b: Int) -> Int {
  var x = a
  var y = b
  while y != 0 {
    let rest = x % y
    x = y
    y = rest
  }
  x
}";
    assert_eq!(gives(text, &[Value::Int(1071), Value::Int(462)]), "21");
}

#[test]
fn a_break_and_a_continue_are_of_the_loop_they_are_in_and_a_return_of_the_pure() {
    let text = "pure p(xs: List[Int]) -> List[Int] {
  var out: List[Int] = []
  for x in xs {
    if x == 0 { continue }
    for y in xs {
      if y > x { break }
      if y == 7 { return out + [777] }
      out = out + [x * 10 + y]
    }
    while true {
      if x < 100 { break }
      return []
    }
  }
  out
}";
    assert_eq!(gives(text, &[ints(&[1, 0, 2])]), "[11, 10, 21, 20, 22]");
    assert_eq!(gives(text, &[ints(&[3, 7])]), "[33, 73, 777]");
    assert_eq!(gives(text, &[ints(&[1, 100])]), "[]");
}

#[test]
fn a_function_is_given_named_called_and_given_back() {
    let text = "pure each(xs: List[Int], f: pure(Int) -> Int) -> List[Int] { xs.map(|x| f(x)) }
pure adder(n: Int) -> pure(Int) -> Int { |x| x + n }
pure double(x: Int) -> Int { x * 2 }
pure p(xs: List[Int], n: Int) -> (List[Int], List[Int], List[Int], Bool, Bool, Option[Int]) {
  let add = adder(n)
  let both = |x: Int| add(double(x))
  let big = xs.filter(|x| x > n)
  (each(xs, both), each(xs, double), big, xs.any(|x| x == 3), xs.all(|x| x < 3), xs.find(|x| x > 1))
}";
    assert_eq!(gives(text, &[ints(&[1, 2, 3]), Value::Int(2)]), "([4, 6, 8], [2, 4, 6], [3], true, false, some(2))");
}

#[test]
fn a_pure_calls_itself_and_others_that_come_back_to_it() {
    let text = "pure even(n: Int) -> Bool { if n == 0 { true } else { odd(n - 1) } }
pure odd(n: Int) -> Bool { if n == 0 { false } else { even(n - 1) } }
pure fib(n: Int) -> Int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }
pure p(n: Int) -> Text { \"{even(n)} {odd(n)} {fib(n)}\" }";
    assert_eq!(gives(text, &[Value::Int(15)]), "false true 610");
}

#[test]
fn a_case_with_nothing_to_do_does_nothing() {
    let text = "enum Kind { A B }
pure p(n: Int) -> Int {
  let of = if n > 1 { A } else { B }
  var got = n
  match of {
    A -> { got = got * 10 }
    B -> {}
  }
  match of { A -> match n { 2 -> {}, _ -> { got = got + 1 } }, B -> {} }
  got
}";
    assert_eq!([1, 2, 3].map(|n| gives(text, &[Value::Int(n)])), ["1", "20", "31"]);
}

#[test]
fn a_name_that_is_not_wanted_is_written_as_often_as_it_is() {
    let text = "pure pick(f: pure(Int, Int, Int) -> Int) -> Int { f(1, 2, 3) }
pure p(xs: List[(Int, Int, Int)]) -> Int {
  var sum = 0
  for (_, x, _) in xs {
    for _ in 0..2 { for _ in 0..2 { sum = sum + x } }
  }
  let _ = 1
  let _ = 2
  sum + pick(|_, _, n| n)
}";
    let items = [(1, 2, 3), (4, 5, 6)].map(|(a, b, c)| Value::Tuple([a, b, c].map(Value::Int).into_iter().collect()));
    assert_eq!(gives(text, &[Value::List(items.into_iter().collect())]), "31");
}

// Each number written in what a `var` starts from, or is given, is of any kind until a line says which: also one in a
// list, and one a `fold` starts from beside a `var` that has nothing to do with it.
#[test]
fn a_number_in_what_a_var_holds_is_of_the_kind_a_later_line_says() {
    let text = "pure p(x: Decimal) -> (List[Decimal], Map[Text, Decimal], Decimal) {
  var all = []
  var by = [:]
  all = all + [0]
  by = by.with(\"tea\", 1)
  all = all + [x]
  by = by.with(\"milk\", x)
  (all, by, all.fold(0, |sum, one| sum + one))
}";
    let half = Value::Decimal(Decimal::parse("0.5").expect("a decimal"));
    assert_eq!(gives(text, &[half]), "([0, 0.5], [milk: 0.5, tea: 1], 0.5)");
    let wrong = "pure p(x: Decimal) -> Int {\n  var all = [0]\n  all = all + [x]\n  all = all + [\"a\"]\n  1\n}";
    assert!(program(wrong).is_err());
}

struct Few(u64);

impl Hooks for Few {
    fn steps(&self) -> u64 {
        self.0
    }

    fn spent(&mut self, steps: u64) {
        self.0 -= steps;
    }
}

#[test]
fn an_evaluation_stops_when_it_has_taken_its_steps_and_calls_no_deeper_than_they_may() {
    let prog = program(
        "pure forever(n: Int) -> Int { var i = n  while i >= 0 { i = i + 1 }  i }
pure deep(n: Int) -> Int { if n == 0 { 0 } else { 1 + deep(n - 1) } }
pure turns(n: Int) -> Int { var i = 0  for j in 0..n { i = i + j }  i }",
    )
    .expect("it compiles");
    let code = Code::new(&prog);
    let mut machine = Machine::new();
    let mut run = |name: &str, n: i64, steps: u64| {
        let mut hooks = Few(steps);
        let gave = machine.run(&code, code.pure(name).expect("a pure"), [Value::Int(n)], &mut hooks, &NoNames);
        (gave, hooks.0)
    };
    assert_eq!(run("forever", 0, 10_000), (Err(Stop::Spent(", in forever at line 1".into())), 0));
    assert_eq!(run("turns", 100, 1000).0, Ok(Value::Int(4950)));
    // The call, and each turn after the first.
    assert_eq!(run("turns", 100, 1000).1, 900);
    assert_eq!(run("deep", 50_000, 1_000_000).0, Ok(Value::Int(50_000)));
    assert!(matches!(run("deep", 10_000_000, 100_000_000).0, Err(Stop::Said(why)) if why.contains("calls went")));
}

// What the pure `p` of a program gives of a number, and the steps it takes for it.
fn takes(text: &str, n: i64) -> (String, u64) {
    const MOST: u64 = 100_000_000;
    let prog = program(text).unwrap_or_else(|why| panic!("{why}\n{text}"));
    let code = Code::new(&prog);
    let mut hooks = Few(MOST);
    let gave = Machine::new().run(&code, code.pure("p").expect("the pure p"), [Value::Int(n)], &mut hooks, &NoNames);
    (gave.map_or_else(|why| format!("{why:?}"), |value| value.show()), MOST - hooks.0)
}

// How many more steps the pure `p` of a program takes for a number than for another.
fn more(text: &str, few: i64, many: i64) -> u64 {
    takes(text, many).1 - takes(text, few).1
}

// A pure written where it is called is written so in the functions of others too, and one that calls itself in a
// function it makes, or is one it gives, is not written inside itself without end.
#[test]
fn a_function_that_calls_the_pure_it_is_in_is_written_once() {
    let calls = "pure p(z: Int) -> Int { let c = |g: Int| if z > 0 { p(z - 1) } else { g + 3 }  c(z) }";
    assert_eq!(gives(calls, &[Value::Int(5)]), "3");
    let given = "pure ap(h: pure(Int) -> Int, n: Int) -> Int { h(n) }
pure p(z: Int) -> Int { if z == 0 { 0 } else { 1 + ap(p, z - 1) } }";
    assert_eq!(gives(given, &[Value::Int(7)]), "7");
    let both = "pure ap(h: pure(Int) -> Int, n: Int) -> Int { h(n) }
pure other(z: Int) -> Int { if z == 0 { 0 } else { ap(|n| p(n) + 1, z - 1) } }
pure p(z: Int) -> Int { if z == 0 { 0 } else { ap(|n| other(n) + 10, z - 1) } }";
    assert_eq!(gives(both, &[Value::Int(4)]), "22");
    // Each of thirty pures calls the one before it twice in a function: written in one another they would be 2^30.
    let calls = |n: i32| {
        let before = n - 1;
        format!(
            "pure p{n}(x: Int) -> Int {{ let f = |y: Int| p{before}(y) + p{before}(y + 1)  if x > 0 {{ f(x) }} else {{ x }} }}"
        )
    };
    let chain = [String::from("pure p0(x: Int) -> Int { x + 1 }"), String::from("pure p(x: Int) -> Int { p30(x) }")];
    let chain = chain.into_iter().chain((1..=30).map(calls)).collect::<Vec<_>>().join("\n");
    assert_eq!(gives(&chain, &[Value::Int(0)]), "0");
}

#[test]
fn what_holds_more_at_one_time_than_a_frame_does_is_refused_wherever_it_is_written() {
    let many = |n: usize| vec!["x"; n].join(", ");
    let tuple = many(30_001);
    for text in [
        format!("pure p(x: Int) -> Int {{ let t = ({tuple})  t.0 }}"),
        format!("pure p(x: Int) -> Int {{ let f = |y: Int| ({tuple}).0  f(x) }}"),
        format!("shared a = 0\neffect e(x: Int) {{\n  allow anyone\n  let t = ({tuple})\n  a <- t.0\n}}"),
        format!("test \"a\" {{\n  let x = 1\n  let t = ({tuple})\n  expect t.0 == 1\n}}"),
        format!("pure p(x: Int) -> Text {{ \"{}\" }}", "{x}".repeat(30_001)),
        format!(
            "enum Many {{ Of({}), None }}\npure p(x: Many) -> Int {{ if x is Of(a{}) {{ a }} else {{ 0 }} }}",
            vec!["Int"; 30_001].join(", "),
            ", _".repeat(30_000)
        ),
    ] {
        let said = program(&text).err().unwrap_or_default();
        assert!(said.contains("this holds more than 30_000 values at one time"), "{}: {said:.200}", &text[..60]);
    }
    // The items of a list are put together a few at a time.
    let list = format!("pure p(x: Int) -> Int {{ let l = [{}]  l.length() }}", many(40_000));
    assert_eq!(gives(&list, &[Value::Int(1)]), "40000");
}

#[test]
fn a_text_is_at_most_as_long_as_what_a_program_gives_however_it_is_made() {
    let too_long = "Said(\"a Text or a Bytes is at most 16.mib, in p at line 1\")";
    for twice in ["t + t", "\"{t}{t}\"", "[t, t].fold(\"\", |all, one| all + one)"] {
        let text = format!(
            "pure p(n: Int) -> Int {{ var t = \"0123456789abcdef\"  for i in 0..n {{ t = {twice} }}  t.length() }}"
        );
        assert_eq!(takes(&text, 20).0, (16 << 20).to_string(), "{twice}");
        assert_eq!(takes(&text, 21).0, too_long, "{twice}");
    }
    let bytes =
        "pure p(n: Int) -> Int { var t = \"0123456789abcdef\".bytes()\n  for i in 0..n { t = t + t }  t.length() }";
    // The line of the loop, the second.
    let too_long = too_long.replace("line 1", "line 2");
    assert_eq!((takes(bytes, 20).0, takes(bytes, 21).0), ((16 << 20).to_string(), too_long));
}

#[test]
fn a_text_that_grows_takes_the_steps_of_what_is_added_and_one_kept_those_of_all_of_it() {
    let piece = "0123456789abcdef".repeat(4);
    let built = |grow: &str| {
        format!("pure p(n: Int) -> Int {{ var t = \"\"  for i in 0..n {{ {grow} }}  t.length() }}")
            .replace("PIECE", &piece)
    };
    // A turn, one more when the text is written with holes, and the 64 bytes it adds: how long it is was counted as it
    // was made.
    for (grow, turn) in [("t = t + \"PIECE\"", 1), ("t = \"{t}PIECE\"", 2)] {
        assert_eq!(takes(&built(grow), 2_000).0, "128000");
        assert_eq!(more(&built(grow), 1_000, 2_000), (turn + 1) * 1_000, "{grow}");
    }
    // One that another name keeps is copied at each turn: a thousand turns of 1001 to 2000 pieces.
    let kept = built("let before = t  t = t + \"PIECE\"  if before.length() < 0 { return 0 }");
    assert!(more(&kept, 1_000, 2_000) > 1_500_000);
}

// What an operation reads and makes is what it takes, as the 64 bytes of a text and the items of a list are each a step.
#[test]
fn an_operation_takes_a_step_for_each_item_and_for_each_64_bytes_it_reads_or_makes() {
    // A turn of the loop, and what is done in it with a text of 6400 bytes and with one of 64.
    let costs = |work: &str| {
        let text = |times: usize| {
            format!(
                "pure long(times: Int) -> Text {{ var t = \"\"  for i in 0..times {{ t = t + \"{}\" }}  t }}
pure p(n: Int) -> Int {{
  let t = long({times})
  let u = long({times})
  let words = [t: 1]
  let seen = Set.of([t])
  var c = 0
  for i in 0..n {{ {work} }}
  c
}}",
                "0123456789abcdef".repeat(4)
            )
        };
        (more(&text(100), 100, 200) - more(&text(1), 100, 200)) / 100
    };
    for reads in [
        "if t == u { c = c + 1 }",
        "if min(t, u) == \"\" { c = c + 1 }",
        "if t.contains(\"z\") { c = c + 1 }",
        "if [t].join(\"\") == \"\" { c = c + 1 }",
        "if [t].has(u) { c = c + 1 }",
        "if t.starts_with(u) { c = c + 1 }",
        "if words[t] is some(at) { c = c + at }",
        "if seen.has(t) { c = c + 1 }",
        "if words.with(u, 2).length() > 9 { c = c + 1 }",
        "if (t, 1) == (u, 1) { c = c + 1 }",
        "if Int.parse(t) is some(at) { c = c + at }",
        "if Id.parse(t) is some(id) { c = c + 1 }",
    ] {
        assert!((99..=300).contains(&costs(reads)), "{reads}: {}", costs(reads));
    }
    assert_eq!(costs("if t.length() == 0 { c = c + 1 }"), 0);

    // A value for each byte of what is listed, and one for each item written.
    let listed = "pure p(n: Int) -> Int { let b = \"0123456789abcdef\".bytes()  var c = 0  for i in 0..n { c = c + b.list().length() }  c }";
    assert_eq!(more(listed, 100, 200), 100 * (2 + 16));
    let written = |what: &str| {
        format!(
            "record Two {{ a: Int, b: Int }}
pure p(n: Int) -> Int {{ var c = 0  for i in 0..n {{ let made = {what}  c = c + 1 }}  c }}"
        )
    };
    for (what, turn, items) in
        [("[i, i, i, i]", 1, 4), ("(i, i, i)", 1, 3), ("[i: i, 0 - 1 - i: i]", 2, 4), ("Two { a: i, b: i }", 1, 2)]
    {
        assert_eq!(more(&written(what), 100, 200), 100 * (turn + items), "{what}");
    }
}

#[test]
fn a_method_of_a_list_takes_the_steps_of_the_values_it_reads_and_makes() {
    // How many more steps a thousand values more take, besides those of the list they are of.
    let costs = |asked: &str| {
        let text = |asked: &str| {
            format!("pure p(n: Int) -> Int {{ let xs = (0..n).map(|i| i * 7919 % 10_007)  let made = {asked}  1 }}")
        };
        more(&text(asked), 1_000, 2_000) - more(&text("1"), 1_000, 2_000)
    };
    for (asked, least, most) in [
        // A part of a list is the values of the list, and copies few of them.
        ("xs.take(n)", 0, 2),
        ("xs.skip(1)", 0, 2),
        ("xs.slice(1, n)", 0, 2),
        // One for each.
        ("xs.reverse()", 1_000, 1_000),
        ("xs.chunks(3)", 1_000, 1_000),
        ("xs.min()", 1_000, 1_000),
        ("xs.partition(|x| x > 7)", 1_000, 1_000),
        ("xs.join(\", \")", 1_000, 1_000),
        // Those of each pair it makes too, and of each list.
        ("xs.enumerate()", 2_000, 2_000),
        ("xs.zip(xs)", 2_000, 2_000),
        ("xs.windows(30)", 30_000, 30_000),
        ("xs.flat_map(|x| xs.take(100))", 100_000, 102_000),
        // How they stand to one another, and to those of the other groups.
        ("xs.sort()", 3_500, 5_000),
        ("xs.sort_by(|x| x % 7)", 3_500, 5_000),
        ("xs.unique()", 10_000, 13_000),
        ("xs.group_by(|x| x % 7)", 3_500, 5_000),
        // A value beside another is read in less than a step, and one put in a place copies few of the others.
        ("xs.has(-1)", 100, 200),
        ("xs.with(4, 5)", 0, 2),
    ] {
        let steps = costs(asked);
        assert!((least..=most).contains(&steps), "{asked}: {steps}");
    }
    // Nothing after the last value asked for is read.
    assert_eq!(takes("pure p(n: Int) -> Int { (0..n).map(|i| i * i).take(3).sum() }", 1_000_000_000), ("5".into(), 4));
}

#[test]
fn a_key_looked_for_takes_the_halvings_of_how_many_there_are_and_a_row_reads_none_of_those_of_the_same_key() {
    let map = "pure p(n: Int) -> Int {
  let held = Map.of((0..1000).map(|i| (i, i)))
  var c = 0
  for i in 0..n { if held[i] is some(at) { c = c + 1 } }
  c
}";
    // 1000 of them are halved ten times.
    assert_eq!(more(map, 100, 200), 100 * (1 + 10));
    // The index of a list is carried by each value put after its last, those of a key it has too.
    let rows = |put: &str| {
        format!(
            "record Item {{ id: Id, n: Int }}
pure nth(n: Int) -> Id {{
  match Id.parse(\"{{1000000000000000 + n}}{{1000000000000000 + n}}\") {{ some(id) -> id, none -> nth(0) }}
}}
pure p(n: Int) -> Int {{
  var held = (0..1000).map(|i| Item {{ id: nth(i), n: i }})
  let first = nth(0)
  let last = nth(999)
  let one = Item {{ id: first, n: 7 }}
  var c = 0
  for i in 0..n {{
    if held[last] is some(it) {{ c = c + it.n }}
    if held[first] is some(it) {{ c = c + it.n }}
    held = {put}
  }}
  c
}}"
        )
    };
    for put in ["held + [one]", "held + [one, one, one]"] {
        assert_eq!(takes(&rows(put), 200).0, (200 * 999).to_string(), "{put}");
        assert!(more(&rows(put), 100, 200) < 100 * 40, "{put}: {}", more(&rows(put), 100, 200));
    }
}

// A turn of a loop, and a call, are a step for the first 16 of the smallest operations on the longest way through their
// lines, and one more for each 16 after them, an operator being two.
#[test]
fn a_turn_and_a_call_take_a_step_for_each_16_operations_of_their_lines() {
    let turn = |lines: &str| {
        let text = format!("pure p(n: Int) -> Int {{\n  var c = 0\n  for i in 0..n {{\n{lines}\n  }}\n  c\n}}");
        more(&text, 100, 200) / 100
    };
    let adds = |many: usize| "    c = c + i\n".repeat(many);
    assert_eq!((turn(&adds(1)), turn(&adds(7)), turn(&adds(80))), (1, 1, 11));
    // The longest way, and not all there are.
    let ways = format!("if i < 0 {{\n{} }} else if i < 1 {{\n{} }} else {{ c = c + 1 }}", adds(80), adds(80));
    assert_eq!(turn(&ways), 11);
    // A loop inside a turn is a step for each of its own turns, and its lines one time of the turn around it.
    let inner = format!("    for j in 0..10 {{\n{} }}", adds(80));
    assert_eq!(turn(&inner), 9 * 11 + 11);
    let leaves = format!("    if c < 0 {{ break }}\n    if i > 0 {{ c = c + 1  continue }}\n{}", adds(80));
    assert_eq!(turn(&leaves), 11);

    // The lines of a function are of its calls, wherever the call leaves them.
    let called = |lines: &str| {
        let text = format!(
            "pure wide(x: Int) -> Int {{\n  var c = 0\n  let i = x\n  if x >= 0 {{ return 0 }}\n{lines}  c\n}}
pure p(n: Int) -> Int {{ var c = 0  for i in 0..n {{ c = c + wide(i) }}  c }}"
        );
        more(&text, 100, 200) / 100
    };
    // A small one is written where it is called.
    assert_eq!((called(&adds(1)), called(&adds(80))), (1, 1 + 11));
    let given = format!("pure p(n: Int) -> Int {{ (0..n).filter(|i| {{ var c = 0\n{}  c > 0 }}).length() }}", adds(80));
    assert!((11..=13).contains(&(more(&given, 100, 200) / 100)), "{}", more(&given, 100, 200));
}

// What takes as long as many additions do is a step of its own, wherever the lines are.
#[test]
fn an_operation_that_takes_as_long_as_16_is_a_step() {
    let turn = |names: &str, line: &str| {
        let lines = |many: usize| {
            let made = (0..many).fold(String::new(), |all, n| all + &format!("    let x{n} = {line}\n"));
            let text = format!(
                "pure p(n: Int) -> Int {{\n{names}\n  var c = 0\n  for i in 0..n {{\n{made}    c = c + 1\n  }}\n  c\n}}"
            );
            more(&text, 100, 200)
        };
        (lines(33) - lines(1)) / 32 / 100
    };
    let decimals = "  var a = 0.5\n  var b = 1.25\n  if n < 0 { a = b }";
    for (names, line, steps) in [
        (decimals, "a + b", 1),
        (decimals, "a < b", 1),
        (decimals, "a.divide(b, 10, \"half_even\")", 1),
        (decimals, "a.fixed(4)", 1),
        (decimals, "\"{a}\"", 1),
        ("  let a = 1.5e3", "a.sin() > 2.0", 0),
        ("  let a = 1.5e3", "Decimal.of(a)", 1),
        ("  let a = \"tea\"", "a.upper()", 1),
        ("  let a = \"tea\"", "a + a", 1),
        ("  let a = \"tea\"", "Int.parse(a)", 1),
        ("  let a = Date.of(2026, 12, 25)", "a.weekday()", 1),
        ("  let a = 1250 eur", "a.split(3)", 1 + 3),
        ("  let a = 1250 eur", "a + a", 0),
        ("  let a = 5", "a * a", 0),
    ] {
        assert_eq!(turn(names, line), steps, "{line}");
    }
}

#[test]
fn a_float_written_with_digits_past_its_own_takes_a_step_for_each() {
    let text = |big: &str| {
        format!("pure p(n: Int) -> Int {{ var c = 0  for i in 0..n {{ c = c + ({big}).fixed(28).length() }}  c }}")
    };
    assert!(more(&text("1.5e300"), 100, 200) > 100 * 300);
    assert!(more(&text("1.5"), 100, 200) < 100 * 5);
}
