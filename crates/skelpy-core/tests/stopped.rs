//! Where a run was when it stopped (`eval::stopped`): a mistake met in a pure says the pure and its line, and those
//! that called it, the innermost first, however the pure was compiled.

use skelpy_core::check::compile::compile;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoHooks, NoNames, Stop};
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::Value;

// The pures of the tests. `half` is small, and is written where it is called; `spread` is not, and is called.
const PURES: &str = "pure half(n: Int) -> Int { 10 / n }
pure halves(all: List[Int]) -> List[Int] {
  all.map(|n| half(n))
}
pure summed(all: List[Int]) -> Int {
  all.fold(0, |total, n|
    total + 100 / n)
}
pure down(n: Int) -> Int {
  if n == 0 { 1 / n } else { down(n - 1) }
}
pure ping(n: Int) -> Int { if n == 0 { 1 / n } else { pong(n - 1) } }
pure pong(n: Int) -> Int {
  let m = n
  ping(m)
}
pure apply(f: pure(Int) -> Int, n: Int) -> Int {
  let m = n + 0
  let k = m + 0
  f(k)
}
pure through(n: Int) -> Int {
  apply(|x| 10 / x, n)
}
pure forever(n: Int) -> Int {
  var i = n
  while i >= 0 {
    i = i + 1
  }
  i
}
pure shown(n: Int) -> Text {
  \"half of ten: {half(n)}\"
}
pure deep(n: Int) -> Int { if n == 0 { 0 } else { 1 + deep(n - 1) } }";

struct Few(u64);

impl Hooks for Few {
    fn steps(&self) -> u64 {
        self.0
    }
}

// Why a pure of the program stops, given a whole number or a list of them: on a thread with the stack of a server's,
// as a pure that calls itself deep needs more than a test's in a build that is not optimised.
fn stops(pure: &str, given: Value) -> Stop {
    let run = || {
        let prog = parse(PURES, None).and_then(compile).expect("it compiles");
        let code = Code::new(&prog);
        let func = code.pure(pure).expect("a pure");
        Machine::new().run(&code, func, [given], &mut Few(1_000_000), &NoNames).expect_err("it stops")
    };
    std::thread::scope(|scope| {
        let on = std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, run).expect("a thread");
        on.join().unwrap_or_else(|why| std::panic::resume_unwind(why))
    })
}

fn said(pure: &str, n: i64) -> String {
    match stops(pure, Value::Int(n)) {
        Stop::Said(why) => why,
        other => panic!("{other:?}"),
    }
}

fn said_of(pure: &str, all: &[i64]) -> String {
    match stops(pure, Value::List(all.iter().copied().map(Value::Int).collect())) {
        Stop::Said(why) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_mistake_says_the_pure_it_was_met_in_and_its_line() {
    assert_eq!(said("half", 0), "division by zero, in half at line 1");
    // The line of what stops, and not the first of what it is part of.
    assert_eq!(said_of("summed", &[4, 0]), "division by zero, in summed at line 7");
}

#[test]
fn the_pures_that_called_it_follow_the_innermost_first() {
    // A small pure is written where it is called, and is named as one that is called is.
    assert_eq!(said_of("halves", &[5, 0]), "division by zero, in half at line 1, called by halves at line 3");
    assert_eq!(said("shown", 0), "division by zero, in half at line 1, called by shown at line 33");
    // A function is of the pure it is written in, whichever calls it.
    assert_eq!(
        said("through", 0),
        "division by zero, in through at line 23, called by apply at line 20, called by through at line 23"
    );
}

#[test]
fn a_pure_that_calls_itself_is_said_once_with_how_many_times() {
    assert_eq!(said("down", 5), "division by zero, in down at line 10, 6 times");
    let deep = said("deep", 10_000_000);
    assert!(deep.starts_with("calls went so deep"), "{deep}");
    assert!(deep.contains(", in deep at line 35, ") && deep.ends_with(" times"), "{deep}");
}

#[test]
fn eight_pures_are_named_and_the_others_counted() {
    let turn = ", called by pong at line 15, called by ping at line 12";
    let first = "division by zero, in ping at line 12";
    assert_eq!(said("ping", 3), format!("{first}{}", turn.repeat(3)));
    assert_eq!(said("ping", 4), format!("{first}{}, called by pong at line 15, and 1 more", turn.repeat(3)));
    assert_eq!(said("ping", 20), format!("{first}{}, called by pong at line 15, and 33 more", turn.repeat(3)));
}

#[test]
fn a_run_that_takes_all_its_steps_says_where_it_took_the_last() {
    assert_eq!(stops("forever", Value::Int(0)), Stop::Spent(", in forever at line 27".into()));
}

#[test]
fn what_is_no_pure_is_not_named() {
    let prog = parse(PURES, None).and_then(compile).expect("it compiles");
    let mut code = Code::new(&prog);
    let asked = parse("pure asked(n: Int) -> Int { 1 / n + half(n) }", None).expect("it parses");
    let skelpy_core::syntax::ast::ItemKind::Pure(pure) = &asked[0].kind else { panic!("a pure") };
    let skelpy_core::syntax::ast::ExprKind::Binop { a: own, b: calls, .. } = &pure.body.kind else { panic!("a sum") };
    let (own, calls) = (code.add(own, &["n"]), code.add(calls, &["n"]));
    let mut machine = Machine::new();
    let mut run = |func| machine.run(&code, func, [Value::Int(0)], &mut NoHooks, &NoNames);
    // An expression of an effect, of a test, or of a page: who asked for it says its line.
    assert_eq!(run(own), Err(Stop::said("division by zero")));
    assert_eq!(run(calls), Err(Stop::said("division by zero, in half at line 1")));
}
