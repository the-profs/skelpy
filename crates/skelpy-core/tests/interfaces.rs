//! Interfaces (docs/design/generics.md): what a kind says it can do and how it does it, a pure that asks a kind for it,
//! which is one pure for each kind it is used with, the interfaces of the language, whose a person's value stays through
//! one, and what is said of each mistake.

use skelpy_core::check::compile::{compile, compile_units};
use skelpy_core::check::modules::Unit;
use skelpy_core::check::program::Program;
use skelpy_core::errors::CompileError;
use skelpy_core::errors::kinds::kind_of;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;
use skelpy_core::syntax::show::written_name;
use std::fmt::Write as _;
use std::sync::Arc;

fn program(text: &str) -> Result<Program, CompileError> {
    parse(text, None).and_then(compile)
}

fn compiled(text: &str) -> Program {
    program(text).unwrap_or_else(|why| panic!("{why}\n{text}"))
}

// Each mistake of a program, what it says and what it says to write.
fn mistakes(text: &str) -> Vec<(String, String)> {
    let Err(first) = program(text) else { return Vec::new() };
    let all = first.into_each();
    all.into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
}

// What the pure `p` of a program gives, as a program writes it.
fn gives(text: &str) -> String {
    let prog = compiled(text);
    let code = Code::new(&prog);
    let func = code.pure("p").expect("a pure p");
    Machine::new().run(&code, func, [], &mut NoHooks, &NoNames).expect("it runs").show()
}

const SHAPES: &str = "interface Shape { pure area(self) -> Float  pure scaled(self, by: Float) -> Self }
interface Named { pure label(self, unit: Text) -> Text }
record Circle { r: Float }
record Rect { w: Float, h: Float }
record Group[T] { items: List[T] }
enum Figure { Dot, Square(Float), Many(List[Figure]) }
implement Shape for Circle {
  pure area(self) -> Float { self.r * self.r * 3 }
  pure scaled(self, by: Float) -> Self { Circle { r: self.r * by } }
}
implement Shape for Rect {
  pure scaled(self, by: Float) -> Rect { Rect { w: self.w * by, h: self.h * by } }
  pure area(self) -> Float { self.w * self.h }
}
implement Shape for Group[T: Shape] {
  pure area(self) -> Float { self.items.sum(|one| one.area()) }
  pure scaled(self, by: Float) -> Self { Group { items: self.items.map(|one| one.scaled(by)) } }
}
implement Shape for Figure {
  pure area(self) -> Float {
    match self { Dot -> 0.0, Square(side) -> side * side, Many(all) -> total(all) }
  }
  pure scaled(self, by: Float) -> Self {
    match self { Dot -> Dot, Square(side) -> Square(side * by), Many(all) -> Many(all.map(|one| one.scaled(by))) }
  }
}
implement Named for Circle { pure label(self, unit: Text) -> Text { \"circle of {self.area()} {unit}\" } }
implement Named for Money[eur] { pure label(self, unit: Text) -> Text { \"{self} {unit}\" } }
implement Named for Map[K: Key, V: Named] {
  pure label(self, unit: Text) -> Text {
    if self.values().first() is some(one) { one.label(unit) } else { \"none\" }
  }
}
pure total[T: Shape](all: List[T]) -> Float { all.sum(|one| one.area()) }
pure largest[T: Shape](all: List[T]) -> Option[T] {
  var found: Option[T] = none
  for one in all {
    if found is some(held) { if one.area() > held.area() { found = some(one) } } else { found = some(one) }
  }
  found
}
pure titled[T: Shape + Named](one: T) -> Text { \"{one.area()}: {one.label(\"m2\")}\" }
pure applied[T](x: T, by: pure(T) -> Float) -> Float { by(x) }
";

#[test]
fn a_pure_of_an_interface_is_that_of_the_kind_it_is_given() {
    for (body, what) in [
        ("Float { Circle { r: 2 }.area() }", "12"),
        ("Float { Shape.area(Rect { w: 2, h: 3 }) }", "6"),
        ("Rect { Rect { w: 2, h: 3 }.scaled(2) }", "{ h: 6, w: 4 }"),
        ("Float { total([Circle { r: 1 }, Circle { r: 2 }]) + total([Rect { w: 1, h: 2 }]) }", "17"),
        ("Option[Rect] { largest([Rect { w: 1, h: 1 }, Rect { w: 2, h: 3 }]) }", "some({ h: 3, w: 2 })"),
        // What holds others has it when they do, however far in.
        ("Float { Group { items: [Group { items: [Circle { r: 1 }] }] }.scaled(2).area() }", "12"),
        ("Float { total([Group { items: [Rect { w: 1, h: 2 }] }]) }", "2"),
        // A kind that holds itself, whose pure calls one that asks for what it is a part of.
        ("Float { Many([Square(2), Dot, Many([Square(1)])]).scaled(2).area() }", "20"),
        ("Text { titled(Circle { r: 1 }) }", "3: circle of 3 m2"),
        ("Text { (250 eur).label(\"each\") }", "EUR 2.50 each"),
        ("Text { [1: 5 eur].label(\"each\") }", "EUR 0.05 each"),
        // One of an interface, or one that asks for it, given as a function.
        ("Float { applied(Circle { r: 1 }, Shape.area) + applied([Circle { r: 1 }], total) }", "6"),
        ("Float { applied([Circle { r: 1 }], |all| total(all)) }", "3"),
        ("List[Float] { [Dot, Square(3)].map(|one| one.area()) }", "[0, 9]"),
    ] {
        assert_eq!(gives(&format!("{SHAPES}pure p() -> {body}")), what, "{body}");
    }
}

#[test]
fn a_pure_is_one_for_each_kind_it_is_used_with() {
    let versions = |text: &str, of: &str| {
        let prog = compiled(&format!("{SHAPES}{text}"));
        prog.pures.keys().filter(|name| written_name(name) == of).map(str::to_string).collect::<Vec<_>>()
    };
    // Figure uses it itself.
    let figures = versions("", "total");
    assert_eq!(figures.len(), 1);
    let twice = "pure p() -> Float { total([Circle { r: 1 }]) + total([Circle { r: 2 }]) + total([Dot]) }";
    let both = versions(twice, "total");
    assert_eq!(both.len(), 2);
    // Its name says the kind, whatever else the program holds, so what is told of a program by its text stays so.
    assert!(both.contains(&figures[0]), "{both:?}");
    // One that nothing uses is checked where it is written, and is no part of what runs.
    assert_eq!(versions("", "titled"), [""; 0]);
    // What a pure asks nothing of is no part of which one it is.
    let paired = "pure paired[A: Shape, B](a: A, b: B) -> Float { a.area() }
pure p() -> Float { paired(Dot, 1) + paired(Dot, \"a\") + paired(Dot, [Dot]) }";
    assert_eq!(versions(paired, "paired").len(), 1);
}

#[test]
fn a_kind_asks_for_what_the_language_says_of_some_kinds() {
    const ASKS: &str = "pure most[T: Ordered](all: List[T]) -> Option[T] {
  var found: Option[T] = none
  for one in all {
    if found is some(held) { if one > held { found = some(one) } } else { found = some(one) }
  }
  found
}
pure larger[T: Ordered](a: T, b: T) -> T { max(a, b) }
pure counted[K: Key](all: List[K]) -> Map[K, Int] {
  var out: Map[K, Int] = [:]
  for one in all { out = out.with(one, out[one].default(0) + 1) }
  out
}
pure joined[T: Shown](all: List[T], by: Text) -> Text {
  var out = \"\"
  for one in all { out = if out == \"\" { \"{one}\" } else { \"{out}{by}{one}\" } }
  out
}
pure dot[T: Number](a: List[T], b: List[T]) -> T {
  var out: T = 0
  for at in 0..a.length() { out = out + a[at].default(0) * b[at].default(0) }
  out
}
pure mean_of[T: Number](all: List[T]) -> Option[T] { if all == [] { none } else { some(all.sum()) } }
enum Suit { Hearts, Spades }
";
    for (body, what) in [
        ("Option[Int] { most([1, 5, 3]) }", "some(5)"),
        ("Option[Text] { most([\"ab\", \"b\", \"a\"]) }", "some(b)"),
        ("Option[Money[eur]] { most([100 eur, 300 eur]) }", "some(EUR 3.00)"),
        ("Option[Duration] { most([1.min, 90.s]) }", "some(1min 30s)"),
        ("Text { larger(\"a\", \"b\") }", "b"),
        ("Map[Text, Int] { counted([\"a\", \"b\", \"a\"]) }", "[a: 2, b: 1]"),
        ("Map[Suit, Int] { counted([Hearts, Hearts]) }", "[Hearts: 2]"),
        ("Map[(Int, Text), Int] { counted([(1, \"a\")]) }", "[(1, a): 1]"),
        ("Text { joined([1, 2, 3], \", \") }", "1, 2, 3"),
        ("Text { joined([Hearts, Spades], \"/\") }", "Hearts/Spades"),
        ("Int { dot([1, 2, 3], [4, 5, 6]) }", "32"),
        ("Float { dot([1.5, 2], [2, 1]) }", "5"),
        ("Decimal { dot([1.5, 2.25], [2, 1]) }", "5.25"),
        ("Option[Int] { mean_of([1, 2]) }", "some(3)"),
        // Of a pure that takes no kind too.
        (
            "List[Bool] { [\"a\" < \"b\", \"b\" <= \"b\", \"B\" > \"a\", \"a\" >= \"ab\"] }",
            "[true, true, false, false]",
        ),
    ] {
        assert_eq!(gives(&format!("{ASKS}pure p() -> {body}")), what, "{body}");
    }
    for (text, says, help) in [
        (
            "pure p() -> Option[List[Int]] { most([[1]]) }",
            "T of most is a kind that has Ordered, and List[Int] has none",
            "what is put in order is a number, an amount, a time of any kind, a Text, a Bool, or a tuple of these",
        ),
        (
            "pure p() -> Int { counted([some(1)]).length() }",
            "K of counted is a kind that has Key, and Option[Int] has none",
            "a key is a number, a Text, a Bool, an Id, a Time, a Duration, a Date, a TimeOfDay, a Zone, an amount, Bytes, or a tuple or a \
             tag of these",
        ),
        (
            "pure p() -> Text { joined([[1]], \"\") }",
            "T of joined is a kind that has Shown, and List[Int] has none",
            "a text shows a number, a Text, a Bool, an Id, a time of any kind, an amount, Bytes, and a tag that holds nothing",
        ),
        (
            "pure p() -> Money[eur] { dot([1 eur], [2 eur]) }",
            "T of dot is a kind that has Number, and Money[eur] has none",
            "a Number is an Int, a Decimal, a Float, or one of so many bits, u8",
        ),
        (
            "pure f[K](x: K) -> Int { counted([x]).length() }",
            "K of counted is a kind that has Key, and K has none",
            "ask it of K where it is taken: K: Key",
        ),
        (
            "pure f[T: Number](x: T) -> T { x / 2 }",
            "cannot / T and T",
            "what a division gives is of its kind, whole or rounded: take it as a function, by: pure(T, T) -> T",
        ),
        (
            "pure f[T: Number](x: T) -> T { x + 1000 }",
            "cannot + T and Int",
            "a number written where T is wanted is whole, from 0 to 127, which every Number holds",
        ),
        ("pure f[T: Ordered](x: T) -> T { x + x }", "cannot + T and T", "ask it of T where it is taken: T: Number"),
        (
            "pure f[T: Ordered](x: T) -> Bool { x < 3 }",
            "cannot order T and Int",
            "T stands for any kind that has Ordered, and does what is said of these: ask it for more, or take what else it does as a function, by: pure(T) -> T",
        ),
        ("pure f[K](x: K) -> Int { Set.of([x]).length() }", "K is not a key", "ask it of K where it is taken: K: Key"),
    ] {
        assert_eq!(mistakes(&format!("{ASKS}{text}")), [(says.to_string(), help.to_string())], "{text}");
    }
}

// Holds each program, after the declarations of `SHAPES`, to its one mistake: what it says, what to write when that is
// said here, and its page.
fn each_says(page: &str, cases: &[(&str, &str, &str)]) {
    for (text, says, help) in cases {
        let all = mistakes(&format!("{SHAPES}{text}"));
        assert_eq!(all.len(), 1, "{text}\n{all:?}");
        assert_eq!(all[0].0, *says, "{text}");
        assert!(help.is_empty() || all[0].1 == *help, "{text}\n{}", all[0].1);
        assert_eq!(kind_of(says), Some(page), "{says}");
    }
}

#[test]
fn an_interface_says_what_its_pures_are_given_and_give() {
    each_says(
        "interface",
        &[
            ("interface None {}", "interface None asks for nothing", "interface None { pure area(self) -> Float }"),
            (
                "interface Same[T] { pure same(self, other: T) -> Bool }",
                "an interface takes no kinds",
                "Self stands in it for the kind that has it: interface Same { pure same(self, other: Self) -> Bool }",
            ),
            (
                "interface Sized { pure size(self) -> Int { 1 } }",
                "Sized says what size is given and gives, and not how it is worked out",
                "each kind that has it says how: implement Sized for Kind { pure size(self) -> Int { ... } }",
            ),
            (
                "interface Sized { pure size(of: Int) -> Int }",
                "size is a pure of a value, which it is given first, by the name self",
                "pure size(self)",
            ),
            (
                "interface Sized { pure size(self, self) -> Int }",
                "self is the value that a pure of an interface is given, and is its first parameter",
                "give this one a name and a kind, shape: Circle",
            ),
            (
                "interface Sized { pure mapped[U](self, by: pure(Int) -> U) -> U }",
                "a pure of an interface takes no kinds of its own",
                "write it with the kinds it is given, or as a pure of the program that takes them",
            ),
            ("interface Sized { effect size(self) }", "interface Sized holds pures, found effect", ""),
            (
                "interface Key { pure size(self) -> Int }",
                "Key is an interface of the language, and no other takes its name",
                "",
            ),
            (
                "pure f(x: Shape) -> Float { x.area() }",
                "Shape is an interface, what a kind can do, and no kind itself",
                "take any kind that has it: pure name[T: Shape](x: T)",
            ),
            // The kind it leaves unknown is no second mistake.
            (
                "pure f(all: List[Shape]) -> Float { total(all) }",
                "Shape is an interface, what a kind can do, and no kind itself",
                "",
            ),
            ("pure f[T: Shape + Shape](x: T) -> Int { 1 }", "T asks for Shape twice", ""),
            ("pure f[T: Shap](x: T) -> Int { 1 }", "unknown interface Shap", "did you mean `Shape`?"),
            (
                "pure f[T: Circle](x: T) -> Int { 1 }",
                "Circle is a record, and not an interface",
                "an interface of the program, or one of the language: Ordered, Key, Shown, Number",
            ),
            ("pure f[T: Int](x: T) -> Int { 1 }", "Int is a kind, and not an interface", ""),
        ],
    );
    let all = mistakes("interface Sized { pure size(self) -> Int  pure size(self) -> Text }");
    assert_eq!(all, [("size is given twice as a pure of Sized".to_string(), String::new())]);
}

#[test]
fn an_implementation_gives_each_pure_that_its_interface_asks_for_once_for_each_kind() {
    const LABEL: &str = "pure label(self, unit: Text) -> Text { unit }";
    let label = |of: &str| format!("implement Named for {of} {{ {LABEL} }}");
    let cases: Vec<(String, &str, &str)> = vec![
        (
            label("Circle"),
            "Named is implemented for Circle twice",
            "the first is on line 27, and a kind has an interface in one way",
        ),
        (
            label("Group"),
            "Group takes one kind, and Named is implemented for every Group, whatever it holds",
            "implement Named for Group[T] { ... }",
        ),
        (
            label("Group[Int]"),
            "Named is implemented for every Group, whatever it holds, and not for one of Int",
            "implement Named for Group[T], or for Group[T: Named] where what it holds has it",
        ),
        (label("Rect[T]"), "Rect takes no kind", "implement Named for Rect { ... }"),
        (
            label("Option[T]"),
            "Option holds a value or none, and has no interface of its own",
            "test it, and use the Named of what it holds",
        ),
        (
            "implement Key for Rect { pure size(self) -> Int { 1 } }".into(),
            "Key is of the language, which says the kinds that have it",
            "a kind of the program is given to what sorts, counts, or shows it with a function, |a| a.name",
        ),
        (
            "implement Named for Rect { pure label(self) -> Text { \"\" } }".into(),
            "label of Rect is not as Named asks for it",
            "pure label(self, unit: Text) -> Text",
        ),
        (
            "implement Shape for Text { pure area(self) -> Float { 1.0 } }".into(),
            "Shape asks Text for scaled too",
            "pure scaled(self, by: Float) -> Self",
        ),
        (
            format!("implement Named for Rect {{ {LABEL} pure size(self) -> Int {{ 1 }} }}"),
            "Named asks for no pure size",
            "Named asks for label; a pure of its own is written beside it",
        ),
        (format!("implement Named for Rect {{ {LABEL} {LABEL} }}"), "label is given twice in Named for Rect", ""),
        (
            "interface Long { pure length(self) -> Int }
implement Long for Text { pure length(self) -> Int { 1 } }"
                .into(),
            "Text has a method length already, so x.length() would be one of two",
            "give the pure of the interface another name",
        ),
        ("pure f() -> Float { Shape.are(Dot) }".into(), "Shape asks for no pure are", "did you mean `area`?"),
    ];
    let cases: Vec<(&str, &str, &str)> = cases.iter().map(|(text, says, help)| (text.as_str(), *says, *help)).collect();
    each_says("interface", &cases);
    each_says(
        "kind-unknown",
        &[(&label("Money"), "Money names its currency", "implement Named for Money[eur] { ... }")],
    );
    assert_eq!(mistakes(&format!("{SHAPES}{}", label("Rct")))[0].0, "unknown type Rct");
    let wrong =
        mistakes(&format!("{SHAPES}implement Named for Rect {{ pure label(self, unit: Text) -> Text {{ 1 }} }}"));
    assert_eq!(wrong[0].0, "Named.label returns Text, found Int");
}

#[test]
fn a_kind_has_what_is_asked_of_it_where_it_is_given() {
    each_says(
        "lacks-interface",
        &[
            (
                "pure f() -> Float { total([1]) }",
                "T of total is a kind that has Shape, and Int has none",
                "implement Shape for Int { pure area(self) -> Float { ... } pure scaled(self, by: Float) -> Self { ... } }",
            ),
            (
                "pure f() -> Float { total([Group { items: [1] }]) }",
                "T of total is a kind that has Shape, and Group[Int] has none, for Int in it",
                "",
            ),
            (
                "pure f() -> Float { Group { items: [1] }.area() }",
                "Shape.area is of a value that has Shape, and Group[Int] has none, for Int in it",
                "",
            ),
            (
                "pure f[T: Named](x: T) -> Float { total([x]) }",
                "T of total is a kind that has Shape, and T has none",
                "ask it of T where it is taken: T: Shape",
            ),
            (
                "record Framed[T: Shape] { of: T }\npure f(x: Framed[Int]) -> Int { x.of }",
                "T of Framed is a kind that has Shape, and Int has none",
                "",
            ),
            (
                "record Framed[T: Shape] { of: T }\npure f() -> Int { Framed { of: 1 }.of }",
                "T of Framed is a kind that has Shape, and Int has none",
                "",
            ),
            (
                "interface Land { pure area(self) -> Float }
implement Land for Rect { pure area(self) -> Float { 1.0 } }
pure f(x: Rect) -> Float { x.area() }",
                "Rect has area by Shape and by Land, and this says neither",
                "write which: Shape.area(...), or Land.area(...)",
            ),
        ],
    );
    each_says(
        "unknown-name",
        &[
            ("pure f(x: Circle) -> Float { x.ara() }", "Circle has no method ara", "did you mean `area`?"),
            (
                "pure f(x: Rect) -> Text { x.label(\"\") }",
                "Rect has no method label",
                "label is of the interface Named: implement Named for Rect { pure label(self, unit: Text) -> Text { ... } }",
            ),
            (
                "pure f(x: Rect) -> Float { area(x) }",
                "unknown pure area",
                "area is asked of a value that has Shape: x.area(), or Shape.area(x)",
            ),
            (
                "pure f[T](x: T) -> Float { x.area() }",
                "T has no methods",
                "area is of the interface Shape: ask it of T where it is taken: T: Shape",
            ),
        ],
    );
    each_says(
        "kind-unknown",
        &[(
            "pure f() -> Float { total([]) }",
            "nothing says which kind T of total is here, which is to have Shape",
            "a value says it, or the kind of what it is put in: var all: List[Int] = []",
        )],
    );
    // What a kind that has it holds may be unknown, when the implementation asks nothing of it.
    let free = "implement Named for Group[T] { pure label(self, unit: Text) -> Text { \"{self.items.length()}\" } }
pure p() -> Text { Group { items: [] }.label(\"\") }";
    assert_eq!(gives(&format!("{SHAPES}{free}")), "0");
}

#[test]
fn a_kind_that_is_longer_each_time_is_refused_wherever_it_grows() {
    const NEST: &str = "interface Deep { pure depth(self, left: Int) -> Int }
record Wrap[T] { of: T }
implement Deep for Int { pure depth(self, left: Int) -> Int { left } }
";
    let help = "one that comes back to itself with a longer kind each time has no end: what grows is a value, such as a \
                List, and not its kind";
    let through = "implement Deep for Wrap[T: Deep] {
  pure depth(self, left: Int) -> Int { if left == 0 { 0 } else { Wrap { of: self }.depth(left - 1) } }
}
pure p() -> Int { Wrap { of: 1 }.depth(3) }";
    let said = "Deep.depth would be for a kind made of more than 256 kinds";
    assert_eq!(mistakes(&format!("{NEST}{through}")), [(said.to_string(), help.to_string())]);
    assert_eq!(kind_of(said), Some("any-kind"));
    // One that is twice as long each time is refused before it fills the memory.
    let twice = "record Pair[A, B] { a: A, b: B }
implement Deep for Pair[A: Deep, B: Deep] {
  pure depth(self, left: Int) -> Int { if left == 0 { 0 } else { Pair { a: self, b: self }.depth(left - 1) } }
}
pure p() -> Int { Pair { a: 1, b: 1 }.depth(3) }";
    assert_eq!(mistakes(&format!("{NEST}{twice}")), [(said.to_string(), help.to_string())]);
    // One whose kinds end is as deep as the program writes it.
    let nested = (0..40).fold("1".to_string(), |held, _| format!("Wrap {{ of: {held} }}"));
    let inward = "implement Deep for Wrap[T: Deep] { pure depth(self, left: Int) -> Int { self.of.depth(left) + 1 } }";
    assert_eq!(gives(&format!("{NEST}{inward}\npure p() -> Int {{ {nested}.depth(3) }}")), "43");
}

// Pures that ask the kinds they take for something, each of which calls the next with two more kinds, are four times as
// many at each step.
#[test]
fn a_program_has_so_many_pures_for_a_kind_each() {
    let steps = |many: usize| {
        let mut out = "interface Deep { pure depth(self) -> Int }
record Wrap[T] { of: T }
record Case[T] { of: T }
implement Deep for Int { pure depth(self) -> Int { self } }
implement Deep for Wrap[T: Deep] { pure depth(self) -> Int { 1 } }
implement Deep for Case[T: Deep] { pure depth(self) -> Int { 1 } }
"
        .to_string();
        for step in 0..many {
            let next = step + 1;
            writeln!(
                out,
                "pure g{step}[T: Deep](x: T) -> Int {{ g{next}(Wrap {{ of: x }}) + g{next}(Case {{ of: x }}) }}"
            )
            .unwrap();
        }
        out + &format!("pure g{many}[T: Deep](x: T) -> Int {{ 1 }}\npure p() -> Int {{ g0(1) }}")
    };
    assert_eq!(gives(&steps(8)), "256");
    let found = mistakes(&steps(14));
    let said = "g13 is one too many: a pure that asks something of a kind is one for each it is used with";
    assert_eq!(found, [(said.to_string(), "a program has 10_000 of them at most".to_string())]);
    assert_eq!(kind_of(said), Some("any-kind"));
}

// Which pure a call is of is known before the program runs, so what holds of a person's value holds of each kind on its
// own: what labels a topic is no person's, though what labels a note is.
#[test]
fn a_persons_value_stays_theirs_through_an_interface() {
    let labels = |of: &str| {
        mistakes(&format!(
            "purpose help \"Helping a person\"
interface Labelled {{ pure label(self) -> Text }}
record Note {{ id: Id, owner: Id, personal body of owner: Text for help }}
record Topic {{ id: Id, name: Text }}
implement Labelled for Note {{ pure label(self) -> Text for help {{ self.body }} }}
implement Labelled for Topic {{ pure label(self) -> Text {{ self.name }} }}
pure labels[T: Labelled](all: List[T]) -> List[Text] {{ all.map(|one| one.label()) }}
shared notes: List[Note] = []
shared topics: List[Topic] = []
shared shown: List[Text] = []
effect add(personal body of caller: Text) for help {{
  allow anyone
  notes[caller] <- Note {{ id: caller, owner: caller, body: body }}
}}
effect publish() locks shown locks {of} {{ allow anyone\n shown <- labels({of}) }}"
        ))
    };
    assert_eq!(labels("topics"), []);
    let help = "say whose the field is in its record, personal note of owner: Text, with owner: Id, or publish a total of \
                many with declassify";
    assert_eq!(labels("notes"), [("a personal value needs a personal field".to_string(), help.to_string())]);
}

// What only one kind makes wrong in a pure is told where that kind is given, with the line it is wrong in.
#[test]
fn a_mistake_for_one_kind_is_told_where_the_kind_is_given() {
    let filed = "interface Labelled { pure label(self) -> Text }
record Card { id: Id, holder: Id, personal text of holder: Text }
record Note { id: Id, owner: Id, personal body of owner: Text }
record Topic { id: Id, name: Text }
record Group[T] { it: T }
implement Labelled for Note { pure label(self) -> Text { self.body } }
implement Labelled for Topic { pure label(self) -> Text { self.name } }
implement Labelled for Group[T: Labelled] { pure label(self) -> Text { self.it.label() } }
pure card[T: Labelled](x: T, holder: Id) -> Card { Card { id: holder, holder: holder, text: x.label() } }
pure deep[T: Labelled](x: T, holder: Id) -> Card { card(Group { it: x }, holder) }
shared notes: List[Note] = []
shared topics: List[Topic] = []
effect right(id: Id) -> Id locks topics { allow anyone\n if topics[id] is some(k) { deep(k, id).id } else { id } }
";
    assert_eq!(mistakes(filed), []);
    let wrong = "effect wrong(id: Id) -> Id locks notes { allow anyone\n if notes[id] is some(k) { deep(k, id).id } else { id } }";
    let first = program(&format!("{filed}{wrong}")).expect_err("a mistake");
    let said = "in card of Group[Note], line 9: text is written as personal data of holder, and is made from that of \
                x.it.owner";
    assert_eq!((first.reason.as_str(), first.span.line, first.span.col), (said, 16, 28));
    assert_eq!((kind_of(said), first.all.len()), (Some("personal-leak"), 0));
}

// The checks that follow a call of a pure follow a method of an interface too.
#[test]
fn a_method_is_followed_as_the_call_of_a_pure() {
    const AREA: &str = "interface Shape { pure area(self) -> Int  pure by(self, how: pure(Int) -> Int) -> Int }
implement Shape for Int { pure area(self) -> Int { self * 2 }  pure by(self, how: pure(Int) -> Int) -> Int { how(self) } }
";
    assert_eq!(gives(&format!("{AREA}pure p() -> Int {{ 4.by(|n| n + 1) }}")), "5");
    let starts =
        "shared base: Int = 3.area()\neffect set(n: Int) { allow anyone\n base <- n }\nevery 1.hour { set(2.area()) }";
    assert_eq!(mistakes(&format!("{AREA}{starts}")), []);
    let published = "record Note { id: Id, owner: Id, level: Int, personal pay of owner: Int }
shared notes: List[Note] = []
interface Weighed { pure weigh(self, other: Self) -> Int }
implement Weighed for Note { pure weigh(self, other: Self) -> Int { self.pay + other.level } }
pure weigh(one: Note, other: Note) -> Int { one.pay + other.level }
effect add(personal pay of caller: Int) { allow anyone
  notes[caller] <- Note { id: caller, owner: caller, level: 1, pay: pay } }
";
    let effect = |body: &str| {
        let effect = "effect publish() -> Int locks notes { allow anyone\n declassify(notes.sum(|p| ";
        mistakes(&format!("{published}{effect}{body})) }}")).into_iter().map(|(said, _)| said).collect::<Vec<_>>()
    };
    let (method, call) = (effect("p.pay + p.weigh(p)"), effect("p.pay + weigh(p, p)"));
    assert_eq!(method, call.iter().map(|said| said.replace("weigh", "Weighed.weigh")).collect::<Vec<_>>());
}

// The kind asked for around a value is that of the value in it, also where what asks for it is an interface.
#[test]
fn a_kind_that_is_known_late_is_known_where_an_interface_asks_for_it() {
    let priced = "interface Priced { pure price(self) -> Int }
record Room { nightly: Int }
implement Priced for Room { pure price(self) -> Int { self.nightly } }
pure cheapest(all: List[Room]) -> Option[Room] {
  all.fold(none, |best, room|
    if best is some(held) and held.price() <= room.price() { best } else { some(room) }
  )
}
pure p() -> Option[Room] { cheapest([Room { nightly: 90 }, Room { nightly: 40 }]) }";
    assert_eq!(gives(priced), "some({ nightly: 40 })");
    let shown = "enum Either[A: Shown, B: Shown] { Left(A), Right(B) }
record Page[T: Shown] { rows: List[T] }
pure left() -> Either[Int, Text] { Left(1) }
pure p() -> Page[Int] { Page { rows: [] } }";
    assert_eq!(gives(shown), "{ rows: [] }");
    let summed = "pure total[T: Number](all: List[T]) -> T { all.fold(0, |sum, x| sum + x) }
pure more[T: Number](all: List[T], a: T) -> T {
  var out = 0
  for x in all { out = out + x }
  1 + 2 + out + a
}
pure p() -> (Int, Float, Decimal) { (total([1, 2]), total([1.5e0, 2]), more([1.5, 2], 1)) }";
    assert_eq!(gives(summed), "(3, 3.5, 7.5)");
    // A method of a value that nothing says the kind of names no pure.
    let unknown = "interface Priced { pure price(self) -> Int }
implement Priced for Int { pure price(self) -> Int { self } }
pure p() -> Int { [].count(|one| one.price() > 1) }";
    assert_eq!(
        mistakes(unknown),
        [(
            "nothing says which kind one is, and price is a pure of an interface".to_string(),
            "give it to a pure that says the kind it takes, pure name(x: Kind) -> ... { x.price() }, or start it from a \
             value of that kind"
                .to_string()
        )]
    );
}

// What a help writes compiles where it is told to be written.
#[test]
fn a_kind_that_has_no_interface_is_told_how_it_would() {
    const ASKED: &str = "interface Shape { pure area(self) -> Int }
record Group[T] { items: List[T] }
record Sorted[T: Ordered] { items: List[T] }
pure f[T: Shape](x: T) -> Int { x.area() }
";
    let write = |kind: &str| format!("implement Shape for {kind} {{ pure area(self) -> Int {{ ... }} }}");
    for (kind, help) in [
        ("List[Int]", write("List[T]")),
        ("Group[Int]", write("Group[T]")),
        ("Sorted[Int]", write("Sorted[T: Ordered]")),
        ("Set[Text]", write("Set[T: Key]")),
        ("Map[Text, Int]", write("Map[K: Key, V]")),
        ("Money[eur]", write("Money[eur]")),
        ("Option[Int]", "test it, and use the Shape of what it holds".into()),
        ("Result[Int, Text]", "test it, and use the Shape of what it holds".into()),
        (
            "(Int, Int)",
            "a tuple has no interface of its own: name what it holds in a record, and implement Shape for it".into(),
        ),
    ] {
        let said = format!("T of f is a kind that has Shape, and {kind} has none");
        assert_eq!(mistakes(&format!("{ASKED}pure p(x: {kind}) -> Int {{ f(x) }}")), [(said, help.clone())]);
        if help.starts_with("implement") {
            let given = help.replace("...", "1");
            assert_eq!(mistakes(&format!("{ASKED}{given}\npure p(x: {kind}) -> Int {{ f(x) }}")), [], "{kind}");
        }
    }
}

fn units(files: &[(&str, &str)]) -> Vec<Unit> {
    let unit = |(path, text): &(&str, &str)| {
        let file = (!path.is_empty()).then(|| format!("{path}.sky"));
        let items = parse(text, file.as_deref().map(Arc::from).as_ref()).unwrap_or_else(|why| panic!("{why}\n{text}"));
        Unit { path: path.to_string(), items, file, ..Unit::default() }
    };
    files.iter().map(unit).collect()
}

fn mistakes_of(files: &[(&str, &str)]) -> Vec<(String, String)> {
    let Err(first) = compile_units(units(files)) else { return Vec::new() };
    let all = first.into_each();
    all.into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
}

// A file calls the methods of the interfaces it has, so what another file declares changes nothing of its lines.
#[test]
fn a_method_is_of_an_interface_that_the_file_has() {
    const CIRCLES: (&str, &str) = ("circles", "export record Circle { r: Int }");
    const A: (&str, &str) = (
        "a",
        "import circles { Circle }
export interface Shape { pure area(self) -> Int }
implement Shape for Circle { pure area(self) -> Int { self.r } }
interface Hidden { pure hid(self) -> Int }
implement Hidden for Circle { pure hid(self) -> Int { self.r } }
export pure hide[T: Hidden](x: T) -> Int { x.hid() }",
    );
    const B: (&str, &str) = (
        "b",
        "import circles { Circle }
export interface Shape { pure area(self) -> Int }
implement Shape for Circle { pure area(self) -> Int { self.r * 100 } }",
    );
    let found = |main: &str| mistakes_of(&[CIRCLES, A, B, ("", &format!("import circles {{ Circle }}\n{main}"))]);
    let area = "pure p(c: Circle) -> Int { c.area() }";
    for main in ["import a { Shape }\nimport b\n", "import a as first\nimport b as second\n"] {
        // With both, neither is said.
        let names = if main.contains("first") { ("first.Shape", "second.Shape") } else { ("b.Shape", "Shape") };
        let (one, two) = if main.contains("first") { names } else { (names.1, names.0) };
        let said = format!("circles.Circle has area by {one} and by {two}, and this says neither");
        let help = format!("write which: {one}.area(...), or {two}.area(...)");
        assert_eq!(found(&format!("{main}{area}")), [(said, help)]);
    }
    assert_eq!(found(&format!("import a {{ Shape }}\n{area}")), []);
    assert_eq!(found(&format!("import b\n{area}")), []);
    // With neither, the help says what to import.
    let said = "circles.Circle has no methods".to_string();
    let help = "area is of the interface a.Shape, which this file does not import: import a { Shape }".to_string();
    assert_eq!(found(area), [(said, help)]);
    // One that its file keeps to itself is of the kinds that file says.
    let said = "T of a.hide is a kind that has a.Hidden, and Int has none".to_string();
    let help = "Hidden is private to its file, so these have it and no other kind: Circle".to_string();
    assert_eq!(found("import a { hide }\npure p(c: Circle) -> Int { hide(3) }"), [(said, help)]);
    // An import of an interface is used by a call of its method, and by nothing else. The file works by being in the
    // program too, as what it implements is used from anywhere.
    let said = "nothing in this file uses what it imports from a".to_string();
    let help = "remove its names, import a, or all of it when another file imports a".to_string();
    assert_eq!(found("import a { Shape }\npure p(c: Circle) -> Int { c.r }"), [(said, help)]);
}

// A program's own methods may have the names of those of a list, and are none of them.
#[test]
fn a_method_of_an_interface_with_the_name_of_one_of_a_list_is_its_own() {
    let program = "
record Pile { cards: List[Int] }
interface Deck {
  pure take(self, many: Int) -> Int
  pure sort(self) -> Pile
  pure min(self) -> Text
  pure enumerate(self) -> List[Int]
  pure map(self, by: pure(Int) -> Int) -> Pile
}
implement Deck for Pile {
  pure take(self, many: Int) -> Int { self.cards.take(many).sum() }
  pure sort(self) -> Pile { Pile { cards: self.cards.sort() } }
  pure min(self) -> Text { \"low\" }
  pure enumerate(self) -> List[Int] { self.cards }
  pure map(self, by: pure(Int) -> Int) -> Pile { Pile { cards: self.cards.map(by) } }
}
pure first_two[T: Deck](of: T) -> Int { of.sort().take(2) }
pure p() -> Text {
  let pile = Pile { cards: [4, 2, 9, 1] }
  let each = pile.enumerate().take(2).map(|n| n + 1).join(\" \")
  \"{pile.take(3)} {first_two(pile)} {pile.min()} {pile.map(|n| n * 2).sort().take(1)} {each}\"
}";
    assert_eq!(gives(program), "15 3 low 2 5 3");
}
