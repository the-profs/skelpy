//! The engine, asked as a screen asks it: what it answers of each thing asked of an expression, of one that stops,
//! of the names a window holds, of what only the page knows, of the steps it may take, and of what a program says of
//! its kinds. That it answers every expression as the evaluator does is held by `conformance/compiled`; here is what
//! is its own.

use skelpy_core::bounds::READ_STEPS;
use skelpy_core::check::program::Program;
use skelpy_core::errors::Span;
use skelpy_core::eval::code::Kinds;
use skelpy_core::package::MapTree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::ast::Expr;
use skelpy_core::syntax::lexer::read_source;
use skelpy_core::syntax::parser::{parse_condition_at, parse_expr_at};
use skelpy_core::value::Value;
use skelpy_engine::data::{self, As, Asked, Given, Pure};
use skelpy_engine::{Answer, Engine, Page};
use std::cell::RefCell;

// A page that knows nothing: no call is on its way, none was refused, it has its server, nobody was forgotten.
struct Quiet;

impl Page for Quiet {
    fn pending(&self, _: &str, _: &[Value]) -> bool {
        false
    }

    fn refusal(&self, _: &str, _: &[Value]) -> Value {
        Value::None
    }

    fn offline(&self) -> bool {
        false
    }

    fn forgotten(&self, _: &Value) -> bool {
        false
    }
}

fn program(source: &str) -> Program {
    match resolve_program(&read_source(source), &MapTree::default(), "engine.sky", false).0 {
        Ok(prog) => prog,
        Err(errors) => panic!("the program does not compile: {errors:?}"),
    }
}

fn written(text: &str) -> Expr {
    parse_expr_at(text, &Span::default()).unwrap_or_else(|_| panic!("{text} is no expression"))
}

fn condition(text: &str) -> Expr {
    parse_condition_at(text, &Span::default()).unwrap_or_else(|_| panic!("{text} is no condition"))
}

// What a screen of a program gives the engine: every pure of the program, and these expressions, each with what is
// asked of it and the names bound around it.
fn given(prog: &Program, exprs: Vec<(As, &[&str], Expr)>) -> Given {
    let pures: Vec<Pure> = prog
        .pures
        .keys()
        .filter_map(|name| {
            let pure = prog.pure(name)?;
            let params = pure.params.iter().map(|param| param.name.clone()).collect();
            Some(Pure { name: name.to_string(), params, body: pure.body.clone() })
        })
        .collect();
    let kinds = Kinds::of(prog, pures.iter().map(|pure| &pure.body).chain(exprs.iter().map(|(_, _, body)| body)));
    let exprs = exprs.into_iter().map(|(asked, params, body)| Asked {
        asked,
        params: params.iter().map(|name| (*name).to_string()).collect(),
        body,
    });
    Given { pures, exprs: exprs.collect(), kinds }
}

// An engine given what a screen of a program asks, as the bytes of a module carry it.
fn loaded(prog: &Program, exprs: Vec<(As, &[&str], Expr)>) -> (Engine, usize) {
    let mut engine = Engine::new();
    let load = engine.load(&data::write(&given(prog, exprs)));
    (engine, load)
}

fn ask(engine: &mut Engine, load: usize, expr: usize, bound: Vec<Value>) -> Answer {
    engine.ask(1, load, expr, bound, READ_STEPS, &Quiet)
}

fn text(of: &str) -> Value {
    Value::text(of)
}

fn list(items: Vec<Value>) -> Value {
    Value::List(items.into())
}

#[test]
fn each_thing_asked_of_an_expression_is_given_as_a_window_draws_it() {
    let prog = program("");
    let held = || written("a0");
    let (mut engine, load) = loaded(
        &prog,
        vec![
            (As::Value, &["a0"], held()),
            (As::Shown, &["a0"], held()),
            (As::Given { aria: false }, &["a0"], held()),
            (As::Given { aria: true }, &["a0"], held()),
            (As::Bound, &["a0"], held()),
            (As::Rows, &["a0"], held()),
        ],
    );
    let two = list(vec![Value::Int(1), Value::Int(2)]);
    // Of each value: itself, the text shown of it, what an attribute given it holds, what one of ARIA holds, whether
    // it holds, and its rows.
    let none = Value::None;
    let no_rows = list(Vec::new());
    let cases = [
        (Value::Int(7), [Value::Int(7), text("7"), text("7"), text("7"), Value::Bool(true), no_rows.clone()]),
        (text("oak"), [text("oak"), text("oak"), text("oak"), text("oak"), Value::Bool(true), no_rows.clone()]),
        // A `Bool` sets an attribute, with nothing in it, or takes it away, and one of ARIA says it.
        (
            Value::Bool(true),
            [Value::Bool(true), text("true"), text(""), text("true"), Value::Bool(true), no_rows.clone()],
        ),
        (
            Value::Bool(false),
            [Value::Bool(false), text("false"), none.clone(), text("false"), Value::Bool(false), no_rows.clone()],
        ),
        // `none` shows nothing, takes an attribute away, and does not hold.
        (none.clone(), [none.clone(), text(""), none.clone(), none.clone(), Value::Bool(false), no_rows.clone()]),
        (two.clone(), [two.clone(), text("[1, 2]"), text("[1, 2]"), text("[1, 2]"), Value::Bool(true), two.clone()]),
    ];
    for (value, answers) in cases {
        for (at, expected) in answers.into_iter().enumerate() {
            let answer = ask(&mut engine, load, at, vec![value.clone()]);
            assert_eq!(answer.stopped, None, "{value:?} asked as {at}");
            assert_eq!(answer.value, Some(expected), "{value:?} asked as {at}");
            assert_eq!(answer.binds, Vec::<Value>::new(), "{value:?} asked as {at}");
        }
    }
}

#[test]
fn what_stops_gives_no_value_and_shows_nothing_and_a_condition_that_stops_does_not_hold() {
    let prog = program("");
    let halved = || written("10 / a0");
    let (mut engine, load) = loaded(
        &prog,
        vec![
            (As::Value, &["a0"], halved()),
            (As::Shown, &["a0"], halved()),
            (As::Given { aria: false }, &["a0"], halved()),
            (As::Given { aria: true }, &["a0"], halved()),
            (As::Bound, &["a0"], condition("10 / a0 > 1")),
            (As::Rows, &["a0"], halved()),
        ],
    );
    let empty = || Some(text(""));
    let stopped = [None, empty(), empty(), empty(), Some(Value::Bool(false)), Some(list(Vec::new()))];
    for (at, expected) in stopped.into_iter().enumerate() {
        let answer = ask(&mut engine, load, at, vec![Value::Int(0)]);
        assert_eq!(answer.stopped.as_deref(), Some("division by zero"), "asked as {at}");
        assert_eq!(answer.value, expected, "asked as {at}");
        assert_eq!(answer.binds, Vec::<Value>::new(), "asked as {at}");
    }
    // And the same expressions, given what they do not stop with, answer.
    assert_eq!(ask(&mut engine, load, 0, vec![Value::Int(5)]).value, Some(Value::Int(2)));
    assert_eq!(ask(&mut engine, load, 1, vec![Value::Int(5)]).value, Some(text("2")));
    assert_eq!(ask(&mut engine, load, 4, vec![Value::Int(5)]).value, Some(Value::Bool(true)));
    assert_eq!(ask(&mut engine, load, 4, vec![Value::Int(10)]).value, Some(Value::Bool(false)));
}

#[test]
fn a_condition_that_holds_gives_what_it_bound_in_the_order_of_its_names() {
    let prog = program("");
    let found = condition("a0 is some(found)");
    let both = condition("a0 is some(first) and a1 is some(second)");
    assert_eq!(skelpy_engine::binds(&found, &["a0"]), ["found"]);
    assert_eq!(skelpy_engine::binds(&both, &["a0", "a1"]), ["first", "second"]);
    assert_eq!(skelpy_engine::binds(&condition("a0 > 1"), &["a0"]), Vec::<String>::new());
    let (mut engine, load) = loaded(&prog, vec![(As::Bound, &["a0"], found), (As::Bound, &["a0", "a1"], both)]);
    let some = |value: Value| Value::Some(value.into());
    let answer = ask(&mut engine, load, 0, vec![some(text("fern"))]);
    assert_eq!((answer.value, answer.binds, answer.stopped), (Some(Value::Bool(true)), vec![text("fern")], None));
    // One that does not hold binds nothing.
    let answer = ask(&mut engine, load, 0, vec![Value::None]);
    assert_eq!((answer.value, answer.binds, answer.stopped), (Some(Value::Bool(false)), Vec::new(), None));
    let answer = ask(&mut engine, load, 1, vec![some(Value::Int(3)), some(Value::Int(4))]);
    assert_eq!((answer.value, answer.binds), (Some(Value::Bool(true)), vec![Value::Int(3), Value::Int(4)]));
    let answer = ask(&mut engine, load, 1, vec![some(Value::Int(3)), Value::None]);
    assert_eq!((answer.value, answer.binds), (Some(Value::Bool(false)), Vec::new()));
}

#[test]
fn a_name_is_read_of_the_window_that_asks_and_of_no_other() {
    let prog = program("shared offset: Int = 100\n\npure doubled(n: Int) -> Int { n * 2 + offset }\n");
    let (mut engine, load) =
        loaded(&prog, vec![(As::Value, &[], written("count + 1")), (As::Value, &["a0"], written("doubled(a0)"))]);
    // The names it is to be told: those its expressions read, and those the pures they reach read.
    let mut names: Vec<&str> = engine.names(load).iter().map(|name| &**name).collect();
    names.sort_unstable();
    assert_eq!(names, ["count", "offset"]);
    let nothing_gives = |name: &str| Some(format!("unknown name {name}"));
    assert_eq!(engine.ask(1, load, 0, Vec::new(), READ_STEPS, &Quiet).stopped, nothing_gives("count"));
    engine.set(1, "count", Some(Value::Int(4)));
    engine.set(1, "offset", Some(Value::Int(100)));
    engine.set(2, "count", Some(Value::Int(40)));
    assert_eq!(engine.ask(1, load, 0, Vec::new(), READ_STEPS, &Quiet).value, Some(Value::Int(5)));
    assert_eq!(engine.ask(2, load, 0, Vec::new(), READ_STEPS, &Quiet).value, Some(Value::Int(41)));
    // A pure reads a name of the window that asks, and another window that holds none of that name stops there.
    assert_eq!(engine.ask(1, load, 1, vec![Value::Int(3)], READ_STEPS, &Quiet).value, Some(Value::Int(106)));
    let answer = engine.ask(2, load, 1, vec![Value::Int(3)], READ_STEPS, &Quiet);
    assert_eq!(answer.stopped, Some("unknown name offset, in doubled at line 3".to_string()));
    // A name told again is the one read, one held no more is not there, and a window that is gone holds none.
    engine.set(1, "count", Some(Value::Int(9)));
    assert_eq!(engine.ask(1, load, 0, Vec::new(), READ_STEPS, &Quiet).value, Some(Value::Int(10)));
    engine.set(1, "count", None);
    assert_eq!(engine.ask(1, load, 0, Vec::new(), READ_STEPS, &Quiet).stopped, nothing_gives("count"));
    assert_eq!(engine.ask(1, load, 1, vec![Value::Int(3)], READ_STEPS, &Quiet).value, Some(Value::Int(106)));
    engine.clear(1);
    assert!(engine.ask(1, load, 1, vec![Value::Int(3)], READ_STEPS, &Quiet).stopped.is_some());
    assert_eq!(engine.ask(2, load, 0, Vec::new(), READ_STEPS, &Quiet).value, Some(Value::Int(41)));
}

#[test]
fn what_stops_in_a_pure_says_the_pure_and_its_line() {
    let prog = program(
        "pure share(total: Int, among: Int) -> Int {\n  let each = total / among\n  each\n}\n\npure shares(total: Int) -> Int {\n  share(total, 0)\n}\n",
    );
    let (mut engine, load) =
        loaded(&prog, vec![(As::Shown, &["a0"], written("share(12, a0)")), (As::Shown, &[], written("shares(12)"))]);
    assert_eq!(ask(&mut engine, load, 0, vec![Value::Int(4)]).value, Some(text("3")));
    let answer = ask(&mut engine, load, 0, vec![Value::Int(0)]);
    assert_eq!(answer.stopped.as_deref(), Some("division by zero, in share at line 2"));
    assert_eq!(answer.value, Some(text("")));
    // One pure that calls another: each is said, the one that stopped first.
    let answer = ask(&mut engine, load, 1, Vec::new());
    assert_eq!(answer.stopped.as_deref(), Some("division by zero, in share at line 2, called by shares at line 7"));
}

#[test]
fn an_expression_takes_the_steps_it_is_given_and_no_more() {
    let prog = program(
        "pure summed(upto: Int) -> Int {\n  var total = 0\n  for n in 0..upto {\n    total = total + n\n  }\n  total\n}\n",
    );
    let (mut engine, load) = loaded(&prog, vec![(As::Value, &["a0"], written("summed(a0)"))]);
    let whole = ask(&mut engine, load, 0, vec![Value::Int(200)]);
    assert_eq!((whole.value.clone(), whole.stopped.clone()), (Some(Value::Int(19_900)), None));
    assert!(whole.spent >= 200, "a loop of two hundred turns takes more steps than {}", whole.spent);
    // More to add takes more steps.
    let longer = ask(&mut engine, load, 0, vec![Value::Int(400)]);
    assert!(longer.spent >= whole.spent + 200, "{} after {}", longer.spent, whole.spent);
    // With the steps it took, and one to spare, it answers the same and takes the same.
    let again = engine.ask(1, load, 0, vec![Value::Int(200)], whole.spent + 1, &Quiet);
    assert_eq!(again, whole);
    // With one step fewer it stops, having taken no more than it was given.
    let short = engine.ask(1, load, 0, vec![Value::Int(200)], whole.spent - 1, &Quiet);
    let said = short.stopped.as_deref().unwrap_or_default();
    assert!(said.starts_with("it takes more than"), "{said}");
    assert_eq!(short.value, None);
    assert!(short.spent < whole.spent, "{} of {}", short.spent, whole.spent);
    // And with none it takes none.
    let none = engine.ask(1, load, 0, vec![Value::Int(200)], 0, &Quiet);
    assert!(none.stopped.is_some());
    assert_eq!(none.spent, 0);
}

// A page that answers what it is asked, and keeps what it was asked.
#[derive(Default)]
struct Asking {
    asked: RefCell<Vec<String>>,
}

impl Page for Asking {
    fn pending(&self, name: &str, first: &[Value]) -> bool {
        self.asked.borrow_mut().push(format!("pending {name} {first:?}"));
        first == [Value::Int(1)]
    }

    fn refusal(&self, name: &str, first: &[Value]) -> Value {
        self.asked.borrow_mut().push(format!("refusal {name} {first:?}"));
        if first == [Value::Int(2)] { Value::Some(Value::text("full").into()) } else { Value::None }
    }

    fn offline(&self) -> bool {
        self.asked.borrow_mut().push("offline".to_string());
        true
    }

    fn forgotten(&self, who: &Value) -> bool {
        self.asked.borrow_mut().push(format!("forgotten {who:?}"));
        *who == Value::Int(3)
    }
}

#[test]
fn what_only_the_page_knows_is_asked_of_the_page() {
    let prog = program("");
    let offline = Expr { kind: skelpy_core::syntax::ast::ExprKind::Offline, ..written("a0") };
    let (mut engine, load) = loaded(
        &prog,
        vec![
            (As::Value, &["a0"], written("pending keep(a0)")),
            (As::Value, &["a0"], written("refusal keep(a0)")),
            (As::Value, &["a0"], offline),
            (As::Value, &["a0"], written("forgotten a0")),
        ],
    );
    let page = Asking::default();
    let mut value = |at: usize, with: i64| engine.ask(1, load, at, vec![Value::Int(with)], READ_STEPS, &page).value;
    assert_eq!(value(0, 1), Some(Value::Bool(true)));
    assert_eq!(value(0, 2), Some(Value::Bool(false)));
    assert_eq!(value(1, 2), Some(Value::Some(text("full").into())));
    assert_eq!(value(1, 1), Some(Value::None));
    assert_eq!(value(2, 0), Some(Value::Bool(true)));
    assert_eq!(value(3, 3), Some(Value::Bool(true)));
    assert_eq!(value(3, 1), Some(Value::Bool(false)));
    assert_eq!(
        *page.asked.borrow(),
        [
            "pending keep [Int(1)]",
            "pending keep [Int(2)]",
            "refusal keep [Int(2)]",
            "refusal keep [Int(1)]",
            "offline",
            "forgotten Int(3)",
            "forgotten Int(1)",
        ]
    );
}

#[test]
fn a_record_is_made_at_the_version_its_program_says() {
    let prog = program(
        "record Crate {\n  label: Text\n  weight: Int\n}\n\nmigrate Crate 1 -> 2 (label: Text) { Crate { label: label, weight: 0 } }\n\npure packed(label: Text) -> Crate { Crate { label: label, weight: 3 } }\n\npure spare() -> Crate { Crate { label: \"spare\", weight: 1 } }\n",
    );
    let made = || written("Crate { label: a0, weight: 5 }");
    // One an expression writes, one a pure makes, and one of a pure that takes nothing, which is worked out once.
    let (mut engine, load) = loaded(
        &prog,
        vec![
            (As::Value, &["a0"], made()),
            (As::Value, &["a0"], written("packed(a0)")),
            (As::Value, &["a0"], written("spare()")),
        ],
    );
    let version = |answer: Answer| match answer.value {
        Some(Value::Rec(record)) => record.ty().clone().map(|(name, version)| (name.to_string(), version)),
        other => panic!("{other:?} is no record"),
    };
    let second = Some(("Crate".to_string(), 2));
    assert_eq!(version(ask(&mut engine, load, 0, vec![text("nails")])), second);
    assert_eq!(version(ask(&mut engine, load, 1, vec![text("nails")])), second);
    assert_eq!(version(ask(&mut engine, load, 2, vec![text("nails")])), second);
    // What is given with nothing of the program's kinds makes it at its first.
    let bare = Given { kinds: Kinds::default(), ..given(&prog, vec![(As::Value, &["a0"], made())]) };
    let mut engine = Engine::new();
    let load = engine.load(&data::write(&bare));
    assert_eq!(version(ask(&mut engine, load, 0, vec![text("nails")])), Some(("Crate".to_string(), 1)));
}

#[test]
fn a_tag_of_the_program_is_a_tag_and_not_a_name_of_the_window() {
    let prog = program("enum Light {\n  Red\n  Green\n}\n\npure go(light: Light) -> Bool { light == Green }\n");
    let (mut engine, load) = loaded(
        &prog,
        vec![
            (As::Value, &[], written("go(Green)")),
            (As::Value, &[], written("go(Red)")),
            (As::Shown, &[], written("Red")),
        ],
    );
    // No name is to be told: `Green` and `Red` are the program's own.
    assert!(engine.names(load).is_empty(), "{:?}", engine.names(load));
    assert_eq!(ask(&mut engine, load, 0, Vec::new()).value, Some(Value::Bool(true)));
    assert_eq!(ask(&mut engine, load, 1, Vec::new()).value, Some(Value::Bool(false)));
    assert_eq!(ask(&mut engine, load, 2, Vec::new()).value, Some(text("Red")));
}

#[test]
fn an_expression_that_was_not_given_stops() {
    let prog = program("");
    let (mut engine, load) = loaded(&prog, vec![(As::Value, &[], written("1 + 1"))]);
    assert_eq!(ask(&mut engine, load, 0, Vec::new()).value, Some(Value::Int(2)));
    let not_given = Some("the engine was asked an expression it was not given".to_string());
    for (load, expr) in [(load, 1), (load + 1, 0)] {
        let answer = ask(&mut engine, load, expr, Vec::new());
        assert_eq!(answer.stopped, not_given);
        assert_eq!((answer.value, answer.spent), (None, 0));
    }
}

#[test]
fn each_screen_asks_its_own_expressions() {
    let prog = program("");
    let mut engine = Engine::new();
    let first = engine.load(&data::write(&given(&prog, vec![(As::Value, &["a0"], written("a0 + 1"))])));
    let second = engine.load(&data::write(&given(&prog, vec![(As::Value, &["a0"], written("a0 * 10"))])));
    assert_ne!(first, second);
    assert_eq!(ask(&mut engine, first, 0, vec![Value::Int(4)]).value, Some(Value::Int(5)));
    assert_eq!(ask(&mut engine, second, 0, vec![Value::Int(4)]).value, Some(Value::Int(40)));
}

#[test]
fn what_a_screen_gives_is_read_as_it_was_written() {
    let prog = program(
        "record Crate {\n  label: Text\n  weight: Int\n}\n\nmigrate Crate 1 -> 2 (label: Text) { Crate { label: label, weight: 0 } }\n\nenum Light {\n  Red\n  Green\n}\n\npure heavier(crate: Crate) -> Crate {\n  let more = crate.weight + 1\n  Crate { ..crate, weight: more }\n}\n\npure lit(light: Light) -> Bool { light == Green }\n",
    );
    let exprs: Vec<(As, &[&str], Expr)> = vec![
        (As::Value, &["a0"], written("heavier(a0)")),
        (As::Shown, &["a0"], written("a0")),
        (As::Given { aria: false }, &["a0"], written("a0")),
        (As::Given { aria: true }, &["a0"], written("a0")),
        (As::Bound, &["a0", "a1"], condition("a0 is some(found) and lit(Green)")),
        (As::Rows, &[], written("[Red, Green]")),
    ];
    let first = given(&prog, exprs);
    assert_eq!(first.kinds.tags.len(), 2, "{:?}", first.kinds.tags);
    assert_eq!(first.kinds.versions.get("Crate"), Some(&2));
    assert!(first.kinds.nests.is_some());
    let wrote = data::write(&first);
    let read = data::read(&wrote);
    assert_eq!(data::write(&read), wrote);
    assert_eq!(
        read.exprs.iter().map(|expr| expr.asked).collect::<Vec<_>>(),
        first.exprs.iter().map(|expr| expr.asked).collect::<Vec<_>>()
    );
    assert_eq!(read.exprs[4].params, ["a0", "a1"]);
    assert_eq!(read.pures.iter().map(|pure| pure.name.as_str()).collect::<Vec<_>>(), ["heavier", "lit"]);
    assert_eq!(read.pures[0].params, ["crate"]);
    assert_eq!(
        (&read.kinds.tags, &read.kinds.versions, &read.kinds.nests),
        (&first.kinds.tags, &first.kinds.versions, &first.kinds.nests)
    );
    // What says nothing of what nests is read as saying nothing of it, which is not the same as nothing nesting.
    let unsaid = Given { kinds: Kinds { nests: None, ..first.kinds.clone() }, ..first.clone() };
    assert_eq!(data::read(&data::write(&unsaid)).kinds.nests, None);
    let nothing =
        Given { kinds: Kinds { nests: Some(std::collections::HashSet::new()), ..first.kinds.clone() }, ..first };
    assert_eq!(data::read(&data::write(&nothing)).kinds.nests, Some(std::collections::HashSet::new()));
    // And what is no such value asks nothing.
    let empty = data::read(&Value::Int(3));
    assert!(empty.pures.is_empty() && empty.exprs.is_empty());
}
