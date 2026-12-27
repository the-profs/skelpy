//! The constants of a program (`eval::constants`): a pure that takes nothing and asks for nothing outside it is worked
//! out once, as the code is made, and each call of it is that value.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::constants::{Alone, Constants};
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoNames, Stop};
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::Value;
use std::collections::HashMap;

fn program(source: &str) -> Program {
    parse(source, None).and_then(compile).expect("it compiles")
}

fn mistake(source: &str) -> String {
    parse(source, None).and_then(compile).expect_err("a mistake").reason
}

fn ints(all: &[i64]) -> Value {
    Value::List(all.iter().copied().map(Value::Int).collect())
}

// The steps a run may take, and how many it took.
struct Counted(u64, u64);

impl Hooks for Counted {
    fn steps(&self) -> u64 {
        self.0
    }

    fn spent(&mut self, steps: u64) {
        self.1 += steps;
    }
}

// What a pure gives of whole numbers, and the steps it took, of which it has a hundred.
fn counted(code: &Code, pure: &str, given: &[i64]) -> (Result<Value, Stop>, u64) {
    let mut hooks = Counted(100, 0);
    let func = code.pure(pure).expect("a pure");
    let ran = Machine::new().run(code, func, given.iter().copied().map(Value::Int), &mut hooks, &NoNames);
    (ran, hooks.1)
}

// The primes below a hundred, by trial division: more work than a hundred steps.
const PRIMES: &str = "pure primes() -> List[Int] {
  var found: List[Int] = []
  for n in 2..100 {
    if found.all(|p| n % p != 0) {
      found = found + [n]
    }
  }
  found
}
pure nth(n: Int) -> Int { primes()[n].default(0) }
pure first(count: Int) -> Int {
  var sum = 0
  for i in 0..count {
    sum = sum + nth(i)
  }
  sum
}";

#[test]
fn a_pure_that_takes_nothing_is_worked_out_as_the_code_is_made() {
    let prog = program(PRIMES);
    let code = Code::new(&prog);
    let Some(Alone::Gives(primes)) = code.alone().get("primes") else { panic!("{:?}", code.alone()) };
    assert_eq!(primes.items().len(), 25);
    // A call of it is its value, and takes no step: ten turns of the loop that reads it are ten steps.
    assert_eq!(counted(&code, "nth", &[24]), (Ok(Value::Int(97)), 1));
    assert_eq!(counted(&code, "first", &[10]), (Ok(Value::Int(129)), 10));
    // The next code of the program works nothing out again.
    let kept: &Constants = prog.constants.get().expect("kept");
    assert!(std::ptr::eq(kept, code.alone()));
    assert!(std::ptr::eq(Code::new(&prog).alone(), code.alone()));
}

#[test]
fn a_constant_is_made_of_those_it_calls_wherever_they_are_declared() {
    let code = Code::new(&program(
        "pure area() -> Int { side() * side() }
         pure side() -> Int { 2 * unit() }
         pure unit() -> Int { 3 }
         pure squares() -> List[Int] { (0..5).map(|n| n * n) }
         pure grown() -> List[Int] {
           var all = squares()
           all = all + [area()]
           all
         }
         pure scaled(n: Int) -> Int { n * area() }
         pure kept() -> List[Int] { squares() }",
    ));
    assert_eq!(code.alone().get("area"), Some(&Alone::Gives(Value::Int(36))));
    assert_eq!(code.alone().get("scaled"), None);
    assert_eq!(counted(&code, "scaled", &[2]), (Ok(Value::Int(72)), 1));
    // What is made of a constant under another name leaves the constant what it was.
    assert_eq!(counted(&code, "grown", &[]).0, Ok(ints(&[0, 1, 4, 9, 16, 36])));
    assert_eq!(counted(&code, "kept", &[]).0, Ok(ints(&[0, 1, 4, 9, 16])));
}

#[test]
fn pures_that_call_one_another_are_constants_when_they_end() {
    let code = Code::new(&program(
        "pure even() -> Bool { if count() > 0 { true } else { odd() } }
         pure odd() -> Bool { even() }
         pure count() -> Int { 4 }",
    ));
    assert_eq!(code.alone().get("even"), Some(&Alone::Gives(Value::Bool(true))));
    assert_eq!(code.alone().get("odd"), Some(&Alone::Gives(Value::Bool(true))));
}

#[test]
fn what_reads_the_state_is_worked_out_where_it_is_called() {
    let prog = program(
        "shared stock: Map[Text, Int] = [:]
         shared open: Bool = true
         pure total() -> Int { stock.values().sum() }
         pure is_open() -> Bool { open }
         pure both() -> Int { if is_open() { total() } else { 0 } }",
    );
    let code = Code::new(&prog);
    for pure in ["total", "is_open", "both"] {
        assert_eq!(code.alone().get(pure), Some(&Alone::Asks), "{pure}");
    }
    let func = code.pure("is_open").expect("a pure");
    for open in [true, false] {
        let names: HashMap<String, Value> = HashMap::from([("open".to_string(), Value::Bool(open))]);
        let ran = Machine::new().run(&code, func, [], &mut Counted(100, 0), &names);
        assert_eq!(ran, Ok(Value::Bool(open)));
    }
}

#[test]
fn a_record_the_program_migrates_is_made_where_it_is_asked_for() {
    // A step makes a record at the version it goes to, so one of a kind with steps is made by the one that runs.
    let prog = program(
        "record Size { wide: Int, high: Int, deep: Int }
         record Spot { x: Int, y: Int }
         shared sizes: List[Size] = []
         migrate Size 1 -> 2 (wide: Int, high: Int) { Size { wide: wide, high: high, deep: 1 } }
         pure unit() -> Size { Size { wide: 1, high: 1, deep: 1 } }
         pure units() -> List[Size] { [unit(), unit()] }
         pure origin() -> Spot { Spot { x: 0, y: 0 } }",
    );
    let code = Code::new(&prog);
    assert_eq!(code.alone().get("unit"), Some(&Alone::Asks));
    assert_eq!(code.alone().get("units"), Some(&Alone::Asks));
    assert!(matches!(code.alone().get("origin"), Some(Alone::Gives(Value::Rec(_)))));
}

#[test]
fn one_that_takes_more_steps_than_a_reading_has_is_worked_out_where_it_is_called() {
    let code = Code::new(&program(
        "pure long() -> Int {
           var n = 0
           while n >= 0 { n = (n + 1) % 1000 }
           n
         }",
    ));
    assert_eq!(code.alone().get("long"), Some(&Alone::Asks));
    assert_eq!(counted(&code, "long", &[]).0, Err(Stop::Spent(", in long at line 3".into())));
}

#[test]
fn one_that_stops_is_a_mistake_of_the_program() {
    assert_eq!(
        mistake("pure rate() -> Int { 100 / parts() }\npure parts() -> Int { 3 - 3 }"),
        "rate takes nothing, and stops whenever it is called: division by zero, in rate at line 1"
    );
    // One that calls itself with nothing to end on, and those that call it.
    let deep = mistake("pure depth() -> Int {\n  let below = depth()\n  below + 1\n}");
    let said = "depth takes nothing, and stops whenever it is called: calls went deeper than 100000, one inside another, \
                in depth at line 2, ";
    assert!(deep.starts_with(said), "{deep}");
}

#[test]
fn the_pures_a_window_is_sent_have_their_constants() {
    let prog = parse(PRIMES, None).expect("it reads");
    let pures: Vec<_> = (prog.iter())
        .filter_map(|item| if let ItemKind::Pure(pure) = &item.kind { Some(pure) } else { None })
        .collect();
    let sent = pures
        .iter()
        .map(|pure| (pure.name.as_str(), pure.params.iter().map(|p| p.name.as_str()).collect(), &pure.body));
    let code = Code::of_pures(sent, std::collections::HashSet::new());
    assert!(matches!(code.alone().get("primes"), Some(Alone::Gives(_))));
    assert_eq!(counted(&code, "first", &[10]), (Ok(Value::Int(129)), 10));
}

#[test]
fn a_pure_that_gives_a_function_is_no_constant() {
    // A function is one of the code that made it, and the next code of the program may keep it at another place.
    let text = "pure apply(n: Int) -> Int {
  let twice = |x: Int| x * 2
  let more = up()
  more(twice(n))
}
pure up() -> pure(Int) -> Int { |n| n + 1 }";
    let prog = program(text);
    for _ in 0..2 {
        let code = Code::new(&prog);
        assert_eq!(code.alone().get("up"), Some(&Alone::Asks));
        assert_eq!(counted(&code, "apply", &[5]).0, Ok(Value::Int(11)));
    }
}
