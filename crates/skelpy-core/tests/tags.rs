//! Tags that hold values (docs/design/generics.md): their bytes, their JSON, their order as keys, what a pure reads of
//! one, what the state says of a person inside one, and what is said of each mistake.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::errors::CompileError;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::codec::{decode, encode};
use skelpy_core::value::json::json_of;
use skelpy_core::value::key::Key;
use skelpy_core::value::number::Float;
use skelpy_core::value::{Held, Value};

fn program(text: &str) -> Result<Program, CompileError> {
    parse(text, None).and_then(compile)
}

// Each mistake of a program, what it says and what it says to write.
fn mistakes(text: &str) -> Vec<(String, String)> {
    let Err(first) = program(text) else { return Vec::new() };
    let all = first.into_each();
    all.into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
}

// What the pure `p` of a program gives, as a program writes it.
fn gives(text: &str, args: &[Value]) -> String {
    let prog = program(text).unwrap_or_else(|why| panic!("{why}\n{text}"));
    let code = Code::new(&prog);
    let func = code.pure("p").expect("a pure p");
    Machine::new().run(&code, func, args.iter().cloned(), &mut NoHooks, &NoNames).expect("it runs").show()
}

fn float(n: f64) -> Value {
    Value::Float(Float::of(n).expect("a number"))
}

fn held(tag: &str, values: &[Value]) -> Value {
    Value::Held(Held::new(tag.into(), values.iter().cloned()))
}

const SHAPES: &str = "enum Shape { Circle(Float), Rect(Float, Float), Dot }\n";

#[test]
fn a_tag_that_holds_values_has_its_bytes_its_json_and_its_text() {
    let rect = held("Rect", &[float(1.5), float(2.0)]);
    let bytes = encode(&rect).expect("bytes");
    assert_eq!(bytes[0], 30);
    assert_eq!(decode(&bytes), Ok(rect.clone()));
    let json = |value: &Value| json_of(value, &mut |_| unreachable!("no person's value")).line();
    assert_eq!(json(&rect), r#"{"Rect":[1.5,2]}"#);
    assert_eq!(json(&held("Circle", &[float(1.0)])), r#"{"Circle":1}"#);
    assert_eq!(json(&Value::Tag("Dot".into())), r#""Dot""#);
    assert_eq!(rect.show(), "Rect(1.5, 2)");
    // One that holds nothing is a tag, and has the bytes of one: these are of no value.
    let empty = [&[30u8, 3, 0, 0, 0][..], b"Dot", &[0, 0, 0, 0]].concat();
    assert!(decode(&empty).is_err());
    assert_ne!(held("Circle", &[float(1.0)]), held("Disc", &[float(1.0)]));
    assert_ne!(held("Circle", &[float(1.0)]), held("Circle", &[float(2.0)]));
}

#[test]
fn keys_are_in_the_order_of_their_tags_and_then_of_what_they_hold() {
    let int = |tag: &str, n: i64| held(tag, &[Value::Int(n)]);
    let in_order = [
        Value::Tag("A".into()),
        int("A", -1),
        int("A", 3),
        held("A", &[Value::Int(3), Value::Int(0)]),
        Value::Tag("B".into()),
        int("B", 2),
    ];
    let keys: Vec<Key> = in_order.iter().map(|value| Key::of(value.clone()).expect("a key")).collect();
    for (at, a) in keys.iter().enumerate() {
        for (other, b) in keys.iter().enumerate() {
            assert_eq!(a.cmp(b), at.cmp(&other), "{} and {}", in_order[at].show(), in_order[other].show());
        }
    }
    assert!(Key::of(held("A", &[Value::List(Vec::new().into())])).is_none());
    let text = "enum At { Seat(Int, Text), Standing }
pure p(n: Int) -> List[Int] {
  var by: Map[At, Int] = [Seat(1, \"a\"): 1, Seat(1, \"b\"): 2, Standing: 3, Seat(1, \"a\"): 4]
  [by.length(), by[Seat(n, \"a\")].default(0), by[Seat(n + 1, \"a\")].default(0), by[Standing].default(0)]
}";
    assert_eq!(gives(text, &[Value::Int(1)]), "[3, 4, 0, 3]");
}

#[test]
fn a_pure_reads_what_a_tag_holds_by_the_places_a_case_names() {
    let area = format!(
        "{SHAPES}pure p(s: Shape) -> Float {{
  match s {{ Circle(r) -> 3.0 * r * r, Rect(w, h) -> w * h, Dot -> 0 }}
}}"
    );
    assert_eq!(gives(&area, &[held("Circle", &[float(2.0)])]), "12");
    assert_eq!(gives(&area, &[held("Rect", &[float(2.0), float(4.5)])]), "9");
    assert_eq!(gives(&area, &[Value::Tag("Dot".into())]), "0");
    let tree = "enum Tree { Leaf, Node(Tree, Int, Tree) }
pure put(t: Tree, n: Int) -> Tree {
  match t {
    Leaf -> Node(Leaf, n, Leaf)
    Node(l, at, r) if n < at -> Node(put(l, n), at, r)
    Node(l, at, r) if n > at -> Node(l, at, put(r, n))
    _ -> t
  }
}
pure listed(t: Tree) -> List[Int] { match t { Leaf -> [], Node(l, n, r) -> listed(l) + [n] + listed(r) } }
pure p(xs: List[Int]) -> List[Int] { listed(fold(xs, Leaf) { t, x in put(t, x) }) }";
    let ints = |all: &[i64]| Value::List(all.iter().copied().map(Value::Int).collect());
    assert_eq!(gives(tree, &[ints(&[5, 2, 8, 2, 9, 1])]), "[1, 2, 5, 8, 9]");
    // A test asks of the tag alone, or names what it holds, also through an Option.
    let tests = format!(
        "{SHAPES}pure p(s: Option[Shape]) -> List[Bool] {{
  [s is Rect, s is Rect(w, _) and w > 1, s is Rect(_, h) and h > 1, s is Circle, s is Dot]
}}"
    );
    let some = |value| Value::Some(std::sync::Arc::new(value));
    let rect = held("Rect", &[float(1.0), float(2.0)]);
    assert_eq!(gives(&tests, &[some(rect)]), "[true, false, true, false, false]");
    assert_eq!(gives(&tests, &[some(Value::Tag("Dot".into()))]), "[false, false, false, false, true]");
    assert_eq!(gives(&tests, &[Value::None]), "[false, false, false, false, false]");
}

// A person's value is as much theirs inside a tag as in a row: a case that names it reads what is theirs, and what is
// given or kept of it says so.
#[test]
fn a_persons_value_is_theirs_inside_a_tag() {
    const CARDS: &str = "record Contact { id: Id, personal email of id: Text }
enum Card { Full(Contact), Named(Text), Anon }
shared open: List[Text] = []
";
    let said = |text: &str| mistakes(&format!("{CARDS}{text}")).into_iter().map(|(says, _)| says).collect::<Vec<_>>();
    for text in [
        "effect f(c: Card) locks open { allow anyone\n  match c { Full(k) -> { open <- open + [k.email] }, _ -> {} } }",
        "pure mail(c: Card) -> Text { match c { Full(k) -> k.email, Named(n) -> n, Anon -> \"\" } }
effect f(c: Card) locks open { allow anyone\n  open <- open + [mail(c)] }",
        "effect f(c: Contact) locks open { allow anyone\n  let named = Named(c.email)\n  if named is Named(n) { open <- open + [n] } }",
    ] {
        assert_eq!(said(text), ["a personal value needs a personal field"], "{text}");
    }
    let own =
        "effect f(c: Card) locks open { allow anyone\n  match c { Named(n) -> { open <- open + [n] }, _ -> {} } }";
    assert_eq!(said(own), [""; 0]);
}

#[test]
fn a_mistake_of_a_tag_that_holds_says_what_to_write() {
    let said = |text: &str| mistakes(&format!("{SHAPES}{text}"));
    for (text, says, help) in [
        (
            "pure f(s: Shape) -> Float { match s { Circle(r) -> r, Dot -> 0 } }",
            "this match has no case for Rect(_, _)",
            "Rect(_, _) -> ..., or _ -> ... for all that is left",
        ),
        (
            "pure f(s: Shape) -> Float { match s { Circle(r) -> r, Rect(w) -> w, Dot -> 0 } }",
            "Rect holds 2 values, and this says 1",
            "Rect(_, _)",
        ),
        (
            "pure f(s: Shape) -> Int { match s { Dot(x) -> 1, _ -> 0 } }",
            "Dot holds nothing, and is written alone",
            "Dot",
        ),
        ("pure f() -> Shape { Circle }", "Circle holds one value, and this says none", "Circle(Float)"),
        ("pure f() -> Shape { Rect(1) }", "Rect holds 2 values, and this says 1", "Rect(Float, Float)"),
        ("pure f() -> Shape { Dot() }", "Dot holds nothing, and is written alone", "Dot"),
        ("pure f() -> Shape { Rect(1, \"a\") }", "Rect holds Float, found Text", ""),
        ("pure f(s: Shape) -> Bool { s is Rect(w) }", "Rect holds 2 values, and this says 1", "is Rect(_, _)"),
        ("pure f(s: Shape) -> Bool { s is Rect(w, w) }", "w is named twice", ""),
        ("pure f(n: Int) -> Bool { n is Circle(r) }", "Int is not a tag", ""),
        ("pure f(s: Shape) -> Bool { s is Circle(Dot) }", "Dot is not a shape of Float", ""),
        ("pure f(s: Shape, t: Shape) -> Bool { s < t }", "cannot order Shape and Shape", ""),
        (
            "pure f(s: Shape) -> Text { \"it is {s}\" }",
            "Shape may hold others, and a text shows a value",
            "match it, and show what each holds",
        ),
        (
            "enum Tree { Node(Tree, Int, Tree) }",
            "Tree cannot contain itself",
            "give it a tag that holds none of it, or hold an Option or a List of it",
        ),
        (
            "enum One { Of(Two) }\nrecord Two { one: One }",
            "Two contains itself: Two -> One -> Two",
            "make one of the fields an Option or a List, or keep the Id of the other row",
        ),
        ("enum Of { All(List[Int]), None }\nshared by: Map[Of, Int] = [:]", "Of is not a key", ""),
        ("enum Of { All(Foo) }", "unknown type Foo", ""),
        ("pure f() -> Shape { Circel(1) }", "unknown tag Circel", "did you mean `Circle`?"),
        (
            "enum Way { In, Out }\nenum Size { Small }\npure f(way: Way) -> Int { match way { Up -> 1, _ -> 2 } }",
            "unknown tag Up",
            "Way has In, Out",
        ),
        ("enum Way { In, Out }\npure f(way: Way) -> Bool { way is Up }", "unknown tag Up", "Way has In, Out"),
        (
            "enum Paid { Now(Way), Later }\nenum Way { Card }\n\
             pure f(paid: Paid) -> Int { match paid { Now(Coin) -> 1, Later -> 2 } }",
            "unknown tag Coin",
            "",
        ),
        ("record Pair { a: Int }\npure f() -> Pair { Pair(1) }", "Pair is a record, and is made with its fields", ""),
    ] {
        let all = said(text);
        assert_eq!(all.len(), 1, "{text}\n{all:?}");
        assert_eq!(all[0].0, says, "{text}");
        assert!(help.is_empty() || all[0].1 == help, "{text}\n{}", all[0].1);
    }
    // Each value may be given a tag that can be made: a tree has a leaf, and a list may hold none.
    assert_eq!(said("enum Tree { Leaf, Node(Tree, Tree) }\nenum All { Of(List[All]) }"), []);
}
