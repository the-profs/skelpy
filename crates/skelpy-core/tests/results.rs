//! `Result`, `?`, and `match` (docs/design/results.md): the cases of a `match` held against every value of its kind, one
//! by one; what a `?` leaves, wherever it stands; the bytes and the JSON of `ok` and `err`; and what is said of each
//! mistake.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::codec::{decode, encode};
use skelpy_core::value::json::json_of;
use skelpy_core::value::{Held, Value};
use std::fmt::Write;
use std::sync::Arc;

fn program(text: &str) -> Result<Program, String> {
    parse(text, None).and_then(compile).map_err(|mistake| {
        std::iter::once(&mistake).chain(&mistake.all).map(|one| one.reason.as_str()).collect::<Vec<_>>().join("\n")
    })
}

// What a pure of a program gives of each of these values.
fn given(prog: &Program, pure: &str, args: &[Value]) -> Vec<Value> {
    let code = Code::new(prog);
    let func = code.pure(pure).expect("a pure");
    let mut machine = Machine::new();
    args.iter().map(|arg| machine.run(&code, func, [arg.clone()], &mut NoHooks, &NoNames).expect("it runs")).collect()
}

// Shapes drawn in an order of their own, the same in every run.
struct Draw(u64);

impl Draw {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        usize::try_from(self.0 % n as u64).expect("small")
    }
}

// A kind small enough to name each value of it.
enum Kind {
    Bool,
    Tags,
    Opt(Box<Kind>),
    Res(Box<Kind>, Box<Kind>),
    Two(Box<Kind>, Box<Kind>),
    /// An enum of its own, some of whose tags hold values.
    Held(Vec<(String, Vec<Kind>)>),
}

// What a case takes, as the test reads it.
enum Shape {
    Any,
    Is(Value),
    Some(Box<Shape>),
    Ok(Box<Shape>),
    Err(Box<Shape>),
    Two(Box<Shape>, Box<Shape>),
    Held(String, Vec<Shape>),
    Either(Box<Shape>, Box<Shape>),
}

const TAGS: [&str; 3] = ["Open", "Paid", "Shipped"];

impl Kind {
    fn drawn(draw: &mut Draw, deep: usize) -> Kind {
        let inner = |draw: &mut Draw| Box::new(Kind::drawn(draw, deep - 1));
        match draw.below(if deep == 0 { 2 } else { 8 }) {
            0 => Kind::Bool,
            1 => Kind::Tags,
            2 => Kind::Opt(inner(draw)),
            3 => Kind::Res(inner(draw), inner(draw)),
            4 | 5 => Kind::Two(inner(draw), inner(draw)),
            _ => {
                // A tag is of one enum, so each is named for a number of its own.
                let of = draw.below(1_000_000);
                let tags = (0..=draw.below(3)).map(|at| {
                    let holds = (0..draw.below(3)).map(|_| *inner(draw)).collect();
                    (format!("T{of}x{at}"), holds)
                });
                Kind::Held(tags.collect())
            }
        }
    }

    fn written(&self) -> String {
        match self {
            Kind::Bool => "Bool".into(),
            Kind::Tags => "State".into(),
            Kind::Opt(of) => format!("Option[{}]", of.written()),
            Kind::Res(ok, err) => format!("Result[{}, {}]", ok.written(), err.written()),
            Kind::Two(a, b) => format!("({}, {})", a.written(), b.written()),
            Kind::Held(tags) => format!("Of{}", tags[0].0),
        }
    }

    // The enums it is written with.
    fn declared(&self, out: &mut String) {
        match self {
            Kind::Bool | Kind::Tags => {}
            Kind::Opt(of) => of.declared(out),
            Kind::Res(a, b) | Kind::Two(a, b) => [a, b].iter().for_each(|of| of.declared(out)),
            Kind::Held(tags) => {
                let tag = |(name, holds): &(String, Vec<Kind>)| match holds.as_slice() {
                    [] => name.clone(),
                    holds => format!("{name}({})", holds.iter().map(Kind::written).collect::<Vec<_>>().join(", ")),
                };
                let all = tags.iter().map(tag).collect::<Vec<_>>().join(", ");
                let _ = writeln!(out, "enum {} {{ {all} }}", self.written());
                tags.iter().flat_map(|(_, holds)| holds).for_each(|of| of.declared(out));
            }
        }
    }

    fn values(&self) -> Vec<Value> {
        match self {
            Kind::Bool => vec![Value::Bool(false), Value::Bool(true)],
            Kind::Tags => TAGS.iter().map(|tag| Value::Tag((*tag).into())).collect(),
            Kind::Opt(of) => {
                let held = of.values().into_iter().map(|value| Value::Some(Arc::new(value)));
                std::iter::once(Value::None).chain(held).collect()
            }
            Kind::Res(ok, err) => {
                let done = ok.values().into_iter().map(|value| Value::Ok(Arc::new(value)));
                done.chain(err.values().into_iter().map(|value| Value::Err(Arc::new(value)))).collect()
            }
            Kind::Two(a, b) => {
                let second = b.values();
                a.values()
                    .iter()
                    .flat_map(|a| second.iter().map(|b| Value::Tuple([a.clone(), b.clone()].into())))
                    .collect()
            }
            Kind::Held(tags) => {
                let of = |(name, holds): &(String, Vec<Kind>)| -> Vec<Value> {
                    let each = holds.iter().fold(vec![Vec::new()], |all: Vec<Vec<Value>>, of| {
                        let values = of.values();
                        all.iter()
                            .flat_map(|one| values.iter().map(|v| [&one[..], std::slice::from_ref(v)].concat()))
                            .collect()
                    });
                    let tag: Arc<str> = name.as_str().into();
                    each.into_iter()
                        .map(|values| match values.as_slice() {
                            [] => Value::Tag(tag.clone()),
                            _ => Value::Held(Held::new(tag.clone(), values.into_iter())),
                        })
                        .collect()
                };
                tags.iter().flat_map(of).collect()
            }
        }
    }

    fn shape(&self, draw: &mut Draw) -> Shape {
        match draw.below(8) {
            0 | 1 => return Shape::Any,
            2 => return Shape::Either(Box::new(self.shape(draw)), Box::new(self.shape(draw))),
            _ => {}
        }
        match self {
            Kind::Bool => Shape::Is(Value::Bool(draw.below(2) == 1)),
            Kind::Tags => Shape::Is(Value::Tag(TAGS[draw.below(3)].into())),
            Kind::Opt(_) if draw.below(3) == 0 => Shape::Is(Value::None),
            Kind::Opt(of) => Shape::Some(Box::new(of.shape(draw))),
            Kind::Res(ok, _) if draw.below(2) == 0 => Shape::Ok(Box::new(ok.shape(draw))),
            Kind::Res(_, err) => Shape::Err(Box::new(err.shape(draw))),
            Kind::Two(a, b) => Shape::Two(Box::new(a.shape(draw)), Box::new(b.shape(draw))),
            Kind::Held(tags) => {
                let (name, holds) = &tags[draw.below(tags.len())];
                Shape::Held(name.clone(), holds.iter().map(|of| of.shape(draw)).collect())
            }
        }
    }
}

impl Shape {
    fn written(&self) -> String {
        match self {
            Shape::Any => "_".into(),
            Shape::Is(value) => value.show(),
            Shape::Some(of) => format!("some({})", of.written()),
            Shape::Ok(of) => format!("ok({})", of.written()),
            Shape::Err(of) => format!("err({})", of.written()),
            Shape::Two(a, b) => format!("({}, {})", a.written(), b.written()),
            Shape::Held(name, holds) if holds.is_empty() => name.clone(),
            Shape::Held(name, holds) => {
                format!("{name}({})", holds.iter().map(Shape::written).collect::<Vec<_>>().join(", "))
            }
            Shape::Either(a, b) => format!("{} | {}", a.written(), b.written()),
        }
    }

    // The shapes a case is written of, `Open | Paid` two, each reached or not on its own.
    fn each(&self) -> Vec<&Shape> {
        match self {
            Shape::Either(a, b) => a.each().into_iter().chain(b.each()).collect(),
            one => vec![one],
        }
    }

    fn takes(&self, value: &Value) -> bool {
        match (self, value) {
            (Shape::Any, _) => true,
            (Shape::Is(one), value) => one == value,
            (Shape::Some(of), Value::Some(held))
            | (Shape::Ok(of), Value::Ok(held))
            | (Shape::Err(of), Value::Err(held)) => of.takes(held),
            (Shape::Two(a, b), Value::Tuple(held)) => a.takes(&held[0]) && b.takes(&held[1]),
            (Shape::Held(name, _), Value::Tag(tag)) => **tag == **name,
            (Shape::Held(name, holds), Value::Held(held)) => {
                **held.tag() == **name && holds.iter().zip(held.values()).all(|(shape, value)| shape.takes(value))
            }
            (Shape::Either(a, b), value) => a.takes(value) || b.takes(value),
            _ => false,
        }
    }
}

#[test]
fn a_match_compiles_when_each_value_has_a_case_and_each_case_a_value_and_gives_the_first_that_takes_it() {
    let mut draw = Draw(0x9e37_79b9_7f4a_7c15);
    let (mut whole, mut missing, mut dead) = (0, 0, 0);
    for _ in 0..1500 {
        let kind = Kind::drawn(&mut draw, 2);
        let values = kind.values();
        // Two tags of two places each may hold hundreds of thousands: the rule is the same of fewer.
        if values.len() > 2000 {
            continue;
        }
        let shapes: Vec<Shape> = (0..=draw.below(6)).map(|_| kind.shape(&mut draw)).collect();
        let mut text = format!("enum State {{ {} }}\n", TAGS.join(", "));
        kind.declared(&mut text);
        let _ = write!(text, "pure f(v: {}) -> Int {{\n  match v {{\n", kind.written());
        for (at, shape) in shapes.iter().enumerate() {
            let _ = writeln!(text, "    {} -> {at}", shape.written());
        }
        text.push_str("  }\n}\n");
        let first = |value: &Value| shapes.iter().position(|shape| shape.takes(value));
        let taken: Vec<Option<usize>> = values.iter().map(first).collect();
        let left_out = taken.iter().any(Option::is_none);
        let each: Vec<&Shape> = shapes.iter().flat_map(Shape::each).collect();
        let reached: Vec<Option<usize>> =
            values.iter().map(|value| each.iter().position(|shape| shape.takes(value))).collect();
        let unreached = (0..each.len()).any(|at| !reached.contains(&Some(at)));
        match program(&text) {
            Ok(prog) => {
                assert!(!left_out && !unreached, "it compiles, and a value has no case or a case no value:\n{text}");
                let expected: Vec<Value> =
                    taken.iter().map(|at| Value::Int(i64::try_from(at.expect("a case")).expect("few"))).collect();
                assert_eq!(given(&prog, "f", &values), expected, "{text}");
                whole += 1;
            }
            Err(said) => {
                let (no_case, no_value) = (said.contains("has no case for"), said.contains("no value "));
                assert!(no_case || no_value, "{said}\n{text}");
                assert!(!no_case || left_out, "each value has a case:\n{said}\n{text}");
                assert!(!no_value || unreached, "each case has a value:\n{said}\n{text}");
                missing += usize::from(no_case);
                dead += usize::from(no_value);
            }
        }
    }
    assert!(whole > 100 && missing > 100 && dead > 100, "{whole} whole, {missing} missing, {dead} dead");
}

#[test]
fn a_match_of_a_tuple_written_there_reads_it_as_one_of_a_name() {
    let prog = program(
        "enum State { Open, Paid }
        pure named(v: (State, Option[Int])) -> Text {
          match v { (Open, none) -> \"none\", (Open, some(n)) if n > 3 -> \"{n}\", (s, some(3)) -> \"three\", whole -> show(whole) }
        }
        pure apart(v: (State, Option[Int])) -> Text {
          match (v.0, v.1) { (Open, none) -> \"none\", (Open, some(n)) if n > 3 -> \"{n}\", (s, some(3)) -> \"three\", whole -> show(whole) }
        }
        pure show(v: (State, Option[Int])) -> Text { if v.0 is Paid { \"paid {v.1.default(0)}\" } else { \"open {v.1.default(0)}\" } }",
    )
    .expect("it compiles");
    let some = |n| Value::Some(Arc::new(Value::Int(n)));
    let args: Vec<Value> = ["Open", "Paid"]
        .iter()
        .flat_map(|tag| {
            [Value::None, some(1), some(3), some(4)].map(|n| Value::Tuple([Value::Tag((*tag).into()), n].into()))
        })
        .collect();
    let shown: Vec<String> = given(&prog, "named", &args).iter().map(Value::show).collect();
    assert_eq!(shown, ["none", "open 1", "three", "4", "paid 0", "paid 1", "three", "paid 4"]);
    assert_eq!(given(&prog, "apart", &args), given(&prog, "named", &args));
}

// What a `?` ends is the pure it is in, from inside the loops it is in, or the function it is in, and no other.
#[test]
fn a_question_mark_ends_its_own_pure_from_inside_its_loops_and_its_own_function() {
    let prog = program(
        "pure one(n: Int) -> Result[Int, Text] { if n > 9 { err(\"{n} is over\") } else { ok(n) } }
        pure total(xs: List[Int]) -> Result[Int, Text] {
          var sum = 0
          for x in xs { sum = sum + one(x)? }
          ok(sum)
        }
        pure listed(xs: List[Int]) -> Result[List[Int], Text] {
          var all: List[Int] = []
          for x in xs { all = all + [one(x)?] }
          ok(all)
        }
        pure folded(xs: List[Int]) -> Result[Int, Text] { xs.fold(ok(0), |all, x| ok(all? + one(x)?)) }
        pure deep(xss: List[List[Int]]) -> Result[Int, Text] {
          var sum = 0
          for xs in xss { for x in xs { sum = sum + one(x)? } }
          ok(sum)
        }
        pure started(xs: List[Int]) -> Option[Int] { some((xs[1]? + xs.sum())) }
        pure each(xss: List[List[Int]]) -> List[Int] {
          xss.map(|xs| total(xs).default(0 - 1) + listed(xs).default([0]).length() + folded(xs).default(100) + started(xs).default(1000))
        }
        pure whole(xss: List[List[Int]]) -> (List[Int], Result[Int, Text]) { (each(xss), deep(xss)) }",
    )
    .expect("it compiles");
    let list = |all: &[&[i64]]| {
        Value::List(all.iter().map(|xs| Value::List(xs.iter().map(|x| Value::Int(*x)).collect())).collect())
    };
    let shown: Vec<String> = given(&prog, "whole", &[list(&[&[1, 2], &[3, 10, 4], &[5], &[]]), list(&[&[1], &[2, 3]])])
        .iter()
        .map(Value::show)
        .collect();
    assert_eq!(shown, ["([13, 127, 1011, 1000], err(10 is over))", "([1003, 20], ok(6))"]);
}

#[test]
fn a_question_mark_is_written_after_another_and_before_a_currency() {
    let prog = program(
        "pure twice(o: Option[Option[Int]]) -> Option[Int] { some(o?? + 1) }
        pure price(t: Text) -> Option[Money[eur]] { some(Int.parse(t)? eur) }
        pure fee(large: Bool, n: Int) -> Money[eur] {
          match (large, n) {
            (true, 1) -> 900 eur
            (true, _) -> 5 eur
            (false, _) -> 1 eur
          }
        }
        pure all(o: Option[Option[Int]]) -> (Option[Int], Option[Money[eur]], Option[Money[eur]], Money[eur]) {
          (twice(o), price(\"12\"), price(\"a\"), fee(true, 2))
        }",
    )
    .expect("it compiles");
    let some = |value| Value::Some(Arc::new(value));
    let shown: Vec<String> = given(&prog, "all", &[Value::None, some(Value::None), some(some(Value::Int(1)))])
        .iter()
        .map(Value::show)
        .collect();
    let rest = "some(EUR 0.12), none, EUR 0.05)";
    assert_eq!(shown, [format!("(none, {rest}"), format!("(none, {rest}"), format!("(some(2), {rest}")]);
}

#[test]
fn what_a_place_holds_is_read_after_a_question_mark_and_a_not_turns_a_whole_comparison() {
    let prog = program(
        "enum Place { Start, Mid(Int) }
        pure held(rows: List[List[Int]], at: Int) -> Option[Int] { some(rows[at]?[1]? + rows[0]?[0]?) }
        pure away(place: Place, n: Int) -> Bool { not place is Start and not n == 3 }
        pure high(n: Int) -> Int { n >> 4 }
        pure all(n: Int) -> (Option[Int], Bool, Bool, Bool, Int) {
          (held([[1, 2], [3, 4]], n), away(Start, n), away(Mid(1), n), away(Mid(1), n + 3), high(n * 16))
        }",
    )
    .expect("it compiles");
    let shown: Vec<String> = given(&prog, "all", &[0, 1, 2].map(Value::Int)).iter().map(Value::show).collect();
    assert_eq!(
        shown,
        ["(some(3), false, true, false, 0)", "(some(5), false, true, true, 1)", "(none, false, true, true, 2)"]
    );
}

// What an effect gives is read where it is called: by a name, a `match`, or a `?`, in an effect and in a test.
#[test]
fn an_err_that_an_effect_gives_is_read_where_it_is_called() {
    const STORE: &str = "shared left = 3
        effect store(boxes: Int) -> Result[Int, Text] {
          allow anyone
          if boxes > left { return err(\"{left} left\") }
          left <- left - boxes
          ok(left)
        }
        effect plain() -> Int { allow anyone\n left }
        ";
    for (lines, reads) in [
        ("let gave = store(1)", true),
        ("let _ = store(1)", true),
        ("match store(1) { ok(_) -> {}, err(_) -> {} }", true),
        ("store(1)?\n ok(2)", true),
        ("plain()", true),
        ("store(1)", false),
        ("if left == 0 { store(1) }", false),
        ("match left { 0 -> store(1), _ -> {} }", false),
    ] {
        let gives = if lines.contains('?') { " -> Result[Int, Text]" } else { "" };
        let said = program(&format!("{STORE}effect all(){gives} {{ allow anyone\n {lines}\n }}")).err();
        let expected = (!reads).then(|| "store may give an err, and nothing reads it here".to_string());
        assert_eq!(said, expected, "{lines}");
    }
    for lines in ["store(1)", "let gave = store(1)?", "store(1) as anna?", "store(9)\n expect left == 3"] {
        assert_eq!(program(&format!("{STORE}test \"t\" {{ {lines}\n expect true }}")).err(), None, "{lines}");
    }
}

#[test]
fn an_ok_and_an_err_are_kept_and_written_as_what_they_are() {
    let (ok, err) = (Value::Ok(Arc::new(Value::Int(3))), Value::Err(Arc::new(Value::Tag("Gone".into()))));
    assert_eq!(encode(&ok).expect("bytes")[0], 28);
    assert_eq!(encode(&err).expect("bytes")[0], 29);
    for value in [ok.clone(), err.clone(), Value::Ok(Arc::new(err.clone()))] {
        assert_eq!(decode(&encode(&value).expect("bytes")).expect("a value"), value);
    }
    let json = |value: &Value| json_of(value, &mut |_| unreachable!("no person's value")).line();
    assert_eq!((json(&ok), json(&err)), (r#"{"ok":3}"#.to_string(), r#"{"err":"Gone"}"#.to_string()));
    assert_ne!(ok, Value::Some(Arc::new(Value::Int(3))));
}

#[test]
fn a_mistake_says_what_is_left_out_and_what_to_write() {
    const KINDS: &str = "enum State { Open, Paid, Shipped }\nenum Why { Gone, Full }\nrecord Order { id: Id, state: State, note: Option[Text] }\nshared stock = 5\npure find(n: Int) -> Result[Int, Why] { if n > 3 { err(Full) } else { ok(n) } }\n";
    for (text, says) in [
        ("pure f(s: State) -> Int { match s { Paid -> 1 } }", "this match has no case for Open and Shipped"),
        ("pure f(s: State) -> Int { match s { Paid if stock > 1 -> 1, Open | Shipped -> 2 } }", "no case for Paid"),
        (
            "pure f(o: Order) -> Int { match o { Order { state: Open } -> 1, Order { note: some(_) } -> 2 } }",
            "has no case for Order { state: Paid, note: none }",
        ),
        ("pure f(n: Int) -> Int { match n { 1 -> 1 } }", "a match of Int says what to do with any other value"),
        ("pure f(s: State) -> Int { match s { Paid -> 1, _ -> 2, Open -> 3 } }", "no value reaches Open"),
        ("pure f(s: State) -> Int { match s { Paid | Open -> 1, Shipped -> 2, _ -> 3 } }", "no value is left for _"),
        ("pure f(s: State) -> Int { match s { some(x) -> 1, _ -> 2 } }", "some(x) is not a shape of State"),
        ("pure f(s: State) -> Int { match s { Gone -> 1, _ -> 2 } }", "Gone is a tag of Why, and this is State"),
        ("pure f(p: (Int, Int)) -> Int { match p { (a, a) -> a } }", "a is named twice"),
        ("pure f(o: Option[Int]) -> Int { match o { some(a) | none -> 1 } }", "a is named in a part of a shape"),
        ("pure f(s: State) -> Int { match s { Paid -> 1, _ -> \"a\" } }", "the cases of a match are Int and Text"),
        ("pure f(n: Int) -> Int { find(n)? }", "? ends f with an err of Why, and f gives Int"),
        ("pure f(o: Option[Int]) -> Result[Int, Why] { ok(o?) }", "? ends f with none, and f gives Result[Int, Why]"),
        (
            "pure f(n: Int) -> Result[Int, Text] { ok(find(n)?) }",
            "? ends f with an err of Why, and f gives Result[Int, Text]",
        ),
        ("pure f(n: Int) -> Int { n? }", "Int"),
        ("pure f(a: Bool) -> Int { a ? 1 : 2 }", "a value follows a ? on its line"),
        ("pure f(o: Option[Int]) -> Int { o ?? 2 }", "a value follows a ? on its line"),
        (
            "effect f(n: Int) -> Result[Int, Why] {\n  allow anyone\n  stock <- n\n  let m = find(n)?\n  ok(m)\n}",
            "this ? may end the effect after it has changed something",
        ),
        (
            "effect f(n: Int) -> Result[Int, Why] {\n  allow anyone\n  stock <- n\n  ok(n)\n}\neffect g() {\n  allow anyone\n  f(2)\n}",
            "f may give an err, and nothing reads it here",
        ),
        ("pure f(n: Int) -> Text { \"{find(n)}\" }", "is one of two, and a text shows a value"),
        ("shared all: Map[Result[Int, Text], Int] = [:]", "is not a key"),
        ("shared all: List[Result[Int]] = []", "a Result says the kind it holds when it was done, and when it was not"),
        ("pure f(o: Option[Int]) -> Int { o.default(\"a\") }", "default is Int"),
    ] {
        let said = program(&format!("{KINDS}{text}")).err().unwrap_or_default();
        assert!(said.contains(says), "{text}\n{said}");
    }
}
