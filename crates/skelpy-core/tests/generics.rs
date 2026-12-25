//! Records, enums, and pures that take kinds (docs/design/generics.md): what each use of them stands for, what a pure
//! of any kind gives, whose a person's value stays through one, what the header of a log says of a record that takes
//! kinds, and what is said of each mistake.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::check::schema::{RecordHeader, schema_header, schema_problems};
use skelpy_core::errors::CompileError;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::log::event::{event_from, record};
use skelpy_core::log::kinds::kind_hashes;
use skelpy_core::log::why::why_history;
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::Value;

fn program(text: &str) -> Result<Program, CompileError> {
    parse(text, None).and_then(compile)
}

// Each mistake of a program, what it says and what it says to write.
fn mistakes(text: &str) -> Vec<(String, String)> {
    let Err(first) = program(text) else { return Vec::new() };
    let all = if first.all.is_empty() { vec![first] } else { first.all };
    all.into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
}

fn compiled(text: &str) -> Program {
    program(text).unwrap_or_else(|why| panic!("{why}\n{text}"))
}

// What the pure `p` of a program gives, as a program writes it.
fn gives(text: &str) -> String {
    let prog = compiled(text);
    let code = Code::new(&prog);
    let func = code.pure("p").expect("a pure p");
    Machine::new().run(&code, func, [], &mut NoHooks, &NoNames).expect("it runs").show()
}

const PAGES: &str = "record Page[T] { rows: List[T], best: Option[T] }
enum Tree[T] { Leaf, Node(Tree[T], T, Tree[T]) }
pure best[T](rows: List[T], by: pure(T) -> Int) -> Option[T] {
  var found = none
  for row in rows {
    if found is some(held) { if by(row) > by(held) { found = some(row) } } else { found = some(row) }
  }
  found
}
pure page[T](rows: List[T], by: pure(T) -> Int) -> Page[T] { Page { rows: rows, best: best(rows, by) } }
pure put[T](tree: Tree[T], one: T, by: pure(T) -> Int) -> Tree[T] {
  match tree {
    Leaf -> Node(Leaf, one, Leaf)
    Node(l, at, r) if by(one) < by(at) -> Node(put(l, one, by), at, r)
    Node(l, at, r) if by(one) > by(at) -> Node(l, at, put(r, one, by))
    _ -> tree
  }
}
pure listed[T](tree: Tree[T]) -> List[T] {
  match tree { Leaf -> [], Node(l, one, r) -> listed(l) + [one] + listed(r) }
}
pure mapped[T, U](xs: List[T], each: pure(T) -> U) -> List[U] {
  var out = []
  for x in xs { out = out + [each(x)] }
  out
}
pure swap[A, B](pair: (A, B)) -> (B, A) { (pair.1, pair.0) }
pure same[T](a: T, b: T) -> Bool { a == b }
pure two[T](a: T, b: T) -> List[T] { [a, b] }
";

#[test]
fn one_pure_is_of_every_kind_it_is_given() {
    for (body, what) in [
        ("Page[Text] { page([\"a\", \"bcd\"], |t| t.length()) }", "{ best: some(bcd), rows: [a, bcd] }"),
        ("Page[Int] { page([], |n| n) }", "{ best: none, rows: [] }"),
        ("List[Int] { listed(put(put(put(Leaf, 5, |n| n), 2, |n| n), 9, |n| n)) }", "[2, 5, 9]"),
        ("List[Text] { listed(put(put(Leaf, \"ab\", |t| t.length()), \"c\", |t| t.length())) }", "[c, ab]"),
        ("Int { listed(Leaf).length() }", "0"),
        ("List[(Text, Int)] { mapped([(1, \"a\"), (2, \"b\")], swap) }", "[(a, 1), (b, 2)]"),
        ("List[List[Int]] { mapped([1, 2], |n| [n, n + 1]) }", "[[1, 2], [2, 3]]"),
        ("List[Bool] { [same(some(1), none), same([\"a\"], [\"a\"]), same((1, 2), (1, 3))] }", "[false, true, false]"),
        ("Int { let names = page([(1, \"a\")], |pair| pair.0)  names.rows[0].default((0, \"\")).0 }", "1"),
        // A number written is of the kind of the others, and of the place where the result goes.
        ("List[Float] { two(1, 2.5) }", "[1, 2.5]"),
        ("List[Decimal] { two(1, 2) }", "[1, 2]"),
        ("Page[Float] { Page { rows: [1], best: some(2) } }", "{ best: some(2), rows: [1] }"),
        ("Tree[Option[Float]] { Node(Leaf, some(1), Leaf) }", "Node(Leaf, some(1), Leaf)"),
    ] {
        assert_eq!(gives(&format!("{PAGES}pure p() -> {body}")), what, "{body}");
    }
    // A pure that calls itself, or another and back, with its kinds in other places or of a kind it says.
    let turned = "pure turn[T](x: T, n: Int) -> Int { if n == 0 { 0 } else { turn(\"a\", n - 1) } }
pure swap[A, B](a: A, b: B, n: Int) -> Int { if n == 0 { 1 } else { swap(b, a, n - 1) } }
pure p() -> Int { turn(1, 3) + swap(1, \"a\", 3) }";
    assert_eq!(gives(turned), "1");
}

// Holds each program, after the declarations of `PAGES`, to its one mistake: what it says, and what to write when that is
// said here.
fn each_says(cases: &[(&str, &str, &str)]) {
    for (text, says, help) in cases {
        let all = mistakes(&format!("{PAGES}{text}"));
        assert_eq!(all.len(), 1, "{text}\n{all:?}");
        assert_eq!(all[0].0, *says, "{text}");
        assert!(help.is_empty() || all[0].1 == *help, "{text}\n{}", all[0].1);
    }
}

#[test]
fn a_use_says_a_kind_for_each_that_is_taken_and_is_held_to_it() {
    each_says(&[
        // What a use says.
        ("pure f(x: Page) -> Int { 1 }", "Page says what it holds, Page[...]", "Page[Kind], with a kind for its T"),
        ("pure f(x: Page[Int, Text]) -> Int { 1 }", "Page takes one kind, and is given 2", "Page[T]"),
        (
            "record One { n: Int }\npure f(x: One[Int]) -> Int { 1 }",
            "One holds no other kind, and is written alone",
            "One",
        ),
        ("pure f[T](x: T[Int]) -> Int { 1 }", "T holds no other kind, and is written alone", "T"),
        (
            "pure f(x: T) -> Int { 1 }",
            "unknown type T",
            "a pure, a record, or an enum takes a kind by its name: pure first[T](all: List[T])",
        ),
        (
            "shared kept = Page { rows: [], best: none }",
            "nothing says what kept holds: no effect writes it, and it does not say its kind",
            "shared kept: Page[Kind] = ..., with a kind for its T",
        ),
        (
            "effect f() -> Page { allow anyone\n Page { rows: [1], best: none } }",
            "Page says what it holds, Page[...]",
            "Page[Int], as the body gives",
        ),
        // The names of the kinds taken.
        (
            "pure f[Text](x: Text) -> Int { 1 }",
            "Text is a kind of the language, and no kind taken has its name",
            "choose another name, such as T",
        ),
        (
            "pure f[Page](x: Page) -> Int { 1 }",
            "Page is already a record, and a kind taken of that name would hide it",
            "use another name for the kind taken",
        ),
        (
            "pure f[T, T](x: T) -> Int { 1 }",
            "T is already made here, and a kind taken of that name would hide it",
            "use another name for the kind taken",
        ),
        ("pure f<T>(x: T) -> T { x }", "a kind takes what it holds in brackets, not in < >", "f[T]"),
        // What is given.
        (
            "pure f() -> List[Int] { two(1, \"a\") }",
            "a of two is Text, found Int",
            "a is T, and T is one kind in each call of two",
        ),
        (
            "pure f(x: i32, y: Int) -> List[Int] { two(x, y) }",
            "b of two is i32, found Int",
            "b is T, and T is one kind in each call of two",
        ),
        ("pure f() -> Page[Int] { Page { rows: [\"a\"], best: none } }", "f returns Page[Int], found Page[Text]", ""),
        ("pure f() -> Tree[Int] { Node(Leaf, \"a\", Leaf) }", "f returns Tree[Int], found Tree[Text]", ""),
        ("pure f[T](x: T) -> T { 1 }", "f returns T, found Int", ""),
        (
            "pure f() -> Int { mapped([1], |x| |y: Int| y).length() }",
            "U is the kind of a value, and here it would be pure(Int) -> Int",
            "a pure that is given a function says so in its kind, f: pure(Int) -> Int",
        ),
    ]);
}

#[test]
fn a_value_of_a_kind_taken_is_asked_for_nothing_that_some_kind_has_not() {
    const ANY: &str = "T stands for any kind, and a value of any kind is kept, given, and compared with ==: ask it for \
                       what only some kinds do, T: Shape, an interface, or one of the language, Ordered, Key, Shown, \
                       Number";
    each_says(&[
        (
            "pure f[T](x: T, y: T) -> Bool { x < y }",
            "cannot order T and T",
            "ask it of T where it is taken: T: Ordered",
        ),
        ("pure f[T](x: T, y: T) -> T { x + y }", "cannot + T and T", "ask it of T where it is taken: T: Number"),
        ("pure f[T](x: T) -> Text { x.name }", "T has no field name", ANY),
        ("pure f[T](x: T) -> Int { x.length() }", "T has no methods", ANY),
        ("pure f[T, U](x: T, y: U) -> Bool { x == y }", "cannot compare T with U", ""),
        (
            "pure f[T](x: T) -> Text { \"{x}\" }",
            "a text shows a value, and T may be a kind that is none, as a List is",
            "ask T for what a text shows, T: Shown",
        ),
        ("pure f[T](x: T) -> Bool { not x }", "not wants a Bool, found T", ""),
        (
            "shared seen: Set[Tree[Int]] = Set.of([])\npure f[T](x: T) -> List[Set[T]] { [] }",
            "T is not a key",
            "ask it of T where it is taken: T: Key",
        ),
    ]);
}

#[test]
fn a_kind_has_an_end_and_only_what_is_read_by_the_compiler_takes_one() {
    each_says(&[
        // Kinds with no end, and values with none.
        (
            "record Nest[T] { one: T, inner: Option[Nest[List[T]]] }",
            "Nest comes back to itself with List[T] as T, longer each time",
            "give it T as it is: what grows is a value, such as a List, and not its kind",
        ),
        (
            "pure f[T](x: T, n: Int) -> Int { if n == 0 { 0 } else { g(some(x), n) } }\npure g[T](x: T, n: Int) -> Int { f(x, n - 1) }",
            "f comes back to itself through g with Option[T] as T, longer each time",
            "give it T as it is: what grows is a value, such as a List, and not its kind",
        ),
        (
            "record Box[T] { one: T }\nrecord Line { of: Box[Line] }",
            "Line cannot contain itself",
            "make one of the fields an Option or a List, or keep the Id of the other row",
        ),
        (
            "enum Loop[T] { One(Loop[T]), Two(T, Loop[T]) }",
            "Loop cannot contain itself",
            "give it a tag that holds none of it, or hold an Option or a List of it",
        ),
        // Where none is taken.
        (
            "effect f[T](x: T) { allow anyone }",
            "only a record, an enum, and a pure take kinds",
            "say the kind of each value here, which a pure that takes kinds is given",
        ),
        (
            "pure f() -> Option[Int] { best[Int]([], |n| n) }",
            "a call does not say the kinds that best takes",
            "best(...): what it is given says them, and so does the kind asked for where it is",
        ),
    ]);
    let made = "record Box[T] { one: T }\nrecord Line { of: Box[Option[Line]], all: Page[Line] }";
    assert_eq!(mistakes(&format!("{PAGES}{made}")), []);
}

// A pure is read once, whatever it is given: what it compares whole is asked of the kind each call gives it, and what it
// gives of a person's value is that person's.
#[test]
fn a_persons_value_stays_theirs_through_a_pure_of_any_kind() {
    const PEOPLE: &str = "record Person { id: Id, personal name of id: Text }
record Box[T] { one: T }
shared people: List[Person] = []
shared n = 0
shared names: List[Text] = []
pure same[T](a: T, b: T) -> Bool { a == b }
pure boxed[T](a: T, b: T) -> Bool { same(Box { one: a }, Box { one: b }) }
pure held[T](box: Box[T]) -> T { box.one }
";
    let said = |line: &str| {
        let text = format!(
            "{PEOPLE}effect f() locks people locks n locks names {{ allow anyone\n  for p in people limit 10 {{ {line} }}\n}}"
        );
        mistakes(&text).into_iter().map(|(says, _)| says).collect::<Vec<_>>()
    };
    let decides = "a personal condition cannot write n, which others see";
    for (line, says) in [
        ("if same(p, p) { n <- n + 1 }", Some(decides)),
        ("if boxed(p, p) { n <- n + 1 }", Some(decides)),
        ("if boxed([p.name], []) { n <- n + 1 }", Some(decides)),
        ("if boxed(p.id, caller) { n <- n + 1 }", None),
        ("names <- names + [held(Box { one: p.name })]", Some("a personal value needs a personal field")),
        ("names <- names + [held(Box { one: p }).name]", Some("a personal value needs a personal field")),
        ("if held(Box { one: p }).id == caller { n <- n + 1 }", None),
    ] {
        assert_eq!(said(line), says.into_iter().collect::<Vec<_>>(), "{line}");
    }
}

// One record is of every kind it is used with: its header names what it takes, and the kind of a shared value says which.
#[test]
fn the_log_knows_a_kind_taken_by_its_place() {
    let of = |text: &str| schema_header(&compiled(text));
    let was = of("record Page[T] { id: Id, rows: List[T] }\nshared pages: List[Page[Int]] = []");
    assert_eq!(was[0].kinds, ["T"]);
    assert_eq!(was[0].fields.as_deref(), Some(&["id: Id".to_string(), "rows: List[T]".to_string()][..]));
    let problems = |text: &str, was: &[RecordHeader]| schema_problems(&compiled(text), was);
    let renamed = "record Page[Row] { id: Id, rows: List[Row] }\nshared pages: List[Page[Int]] = []";
    assert_eq!(problems(renamed, &was), [""; 0]);
    let taken = "record Page[T] { id: Id, rows: List[Int] }\nshared pages: List[Page[Int]] = []";
    assert_eq!(
        problems(taken, &was),
        [
            "record Page adds rows: List[Int] and removes rows: List[T] without a migration, and the log holds rows of it as they were: write migrate Page 1 -> 2 (id: Id, rows: List[T]) { Page { ... } }"
        ]
    );
    let two = of("record Two[A, B] { id: Id, a: A, b: B }\nshared all: List[Two[Int, Text]] = []");
    let turned = "record Two[B, A] { id: Id, a: A, b: B }\nshared all: List[Two[Int, Text]] = []";
    assert_eq!(problems(turned, &two).len(), 1);
    // What a shared value holds is said by the kinds it is of, whatever the record calls them.
    let hash = |text: &str| kind_hashes(&compiled(text))[0].1.clone();
    let page =
        |of: &str| hash(&format!("record Page[T] {{ id: Id, rows: List[T] }}\nshared pages: List[Page[{of}]] = []"));
    assert_eq!(page("Int"), page("Int"));
    assert_ne!(page("Int"), page("Text"));
}

// A field is a person's by the kind that holds it, however far in: `why` does not print one that an event wrote before
// the program said so.
#[test]
fn why_does_not_print_what_a_kind_given_holds_of_a_person() {
    let prog = compiled(
        "record Person { id: Id, personal name of id: Text }
record Page[T] { size: Int, best: Option[T] }
shared last: Page[Person] = Page { size: 0, best: none }",
    );
    let page = |size: i64, best: Value| record(vec![("size", Value::Int(size)), ("best", best)]);
    let person = Value::Some(record(vec![("id", Value::Id([1; 16])), ("name", Value::text("Anna"))]).into());
    let change = record(vec![("before", page(0, Value::None)), ("after", page(1, person))]);
    let event = event_from(&record(vec![
        ("seq", Value::Int(1)),
        ("time", Value::Int(0)),
        ("name", Value::text("keep")),
        ("caller", Value::Id([2; 16])),
        ("writes", record(vec![("last", change)])),
    ]));
    let why = |path: &str| why_history(&prog, std::slice::from_ref(&event), path, &[]).expect("a path").join("\n");
    assert!(why("last.size").ends_with(": 0 -> 1"), "{}", why("last.size"));
    assert!(why("last.best.name").ends_with("a person's value, which is not printed"), "{}", why("last.best.name"));
}
