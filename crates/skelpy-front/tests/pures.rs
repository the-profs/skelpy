//! The compiler of expressions, by what it writes and by what it refuses. What the written code computes is held to
//! the evaluator elsewhere, call by call (conformance/compiled): here, that a pure becomes the function it should, and
//! that what is off the list is said with its reason and never written.

use skelpy_core::check::program::Program;
use skelpy_core::package::MapTree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::syntax::lexer::read_source;
use skelpy_front::{Pures, pures};

fn program(source: &str) -> Program {
    let (made, _) = resolve_program(&read_source(source), &MapTree::default(), "app.sky", false);
    made.unwrap_or_else(|_| panic!("the program compiles: {source}"))
}

fn compiled(source: &str) -> Pures {
    pures(&program(source), "./runtime")
}

// The reason a pure is the evaluator's.
fn why(source: &str, pure: &str) -> String {
    let made = compiled(source);
    assert!(made.compiled.iter().all(|known| known.name != pure), "{pure} is compiled: {}", made.module);
    made.engine.into_iter().find(|(name, _)| name == pure).map(|(_, why)| why).expect("the pure")
}

#[test]
fn a_pure_is_a_function_that_counts_its_steps_as_it_is_entered() {
    let made = compiled("pure double(n: Int) -> Int { n * 2 }\n");
    assert_eq!(
        made.module,
        "import { cost, mul } from \"./runtime/values.js\"\n\
         function p0(e, a0) { cost(16); return mul(a0, 2) }\n\
         export const pures = {\n  \"double\": p0,\n}\n"
    );
    assert_eq!(made.compiled.len(), 1);
    assert!(made.engine.is_empty());
}

#[test]
fn a_name_is_an_argument_a_shared_what_a_condition_bound_or_a_tag() {
    let made = compiled(
        "enum Light { Red, Green }\n\
         shared limit: Int = 40\n\
         pure over(n: Int) -> Bool { n > limit }\n\
         pure held(m: Option[Int]) -> Int { if m is some(n) { n + 1 } else { 0 } }\n\
         pure go(l: Light) -> Bool { l == Green }\n",
    );
    assert!(made.module.contains("function p0(e, a0) { cost(16); return gt(a0, N(e, \"limit\")) }"), "{}", made.module);
    assert!(
        made.module
            .contains("let x0, x1; return (((x0 = a0) instanceof Some && (x1 = x0.value, true)) ? add(x1, 1) : 0) }"),
        "{}",
        made.module
    );
    assert!(made.module.contains("const t0 = new Tag(\"Green\")"), "{}", made.module);
    assert!(made.module.contains("return eq(a0, t0) }"), "{}", made.module);
}

#[test]
fn a_pure_that_calls_another_calls_its_function_with_the_names_of_the_program() {
    let made = compiled("pure half(n: Int) -> Int { n / 2 }\npure quarter(n: Int) -> Int { half(half(n)) }\n");
    assert!(made.module.contains("function p1(e, a0) { cost(16); return p0(e, p0(e, a0)) }"), "{}", made.module);
}

#[test]
fn a_person_s_field_reads_as_the_empty_value_of_its_kind_once_forgotten() {
    let made = compiled(
        "record Parcel {\n  id: Id\n  sender: Id\n  personal address of sender: Text\n  weight: Int\n}\n\
         pure to(p: Parcel) -> Text { p.address }\n\
         pure heavy(p: Parcel) -> Bool { p.weight > 3 }\n",
    );
    assert!(made.module.contains("return fieldOr(a0, \"address\", \"\") }"), "{}", made.module);
    assert!(made.module.contains("return gt(field(a0, \"weight\"), 3) }"), "{}", made.module);
}

#[test]
fn what_is_off_the_list_is_the_evaluator_s_and_says_why() {
    // A kind of number JavaScript does not hold as the evaluator does.
    assert_eq!(why("pure twice(a: Float) -> Float { a * 2.0 }\n", "twice"), "* of these kinds");
    assert_eq!(why("pure both(a: Decimal) -> Decimal { a + a }\n", "both"), "+ of these kinds");
    assert_eq!(why("pure both(a: Money[eur]) -> Money[eur] { a + a }\n", "both"), "+ of these kinds");
    // A whole number written past what JavaScript holds exactly.
    assert_eq!(
        why("pure far(a: Int) -> Int { a + 9007199254740993 }\n", "far"),
        "a number past 2^53 written in the program"
    );
    // A pure that reaches itself, whose calls the evaluator counts the depth of.
    assert_eq!(
        why("pure down(a: Int) -> Int { if a <= 0 { 0 } else { down(a - 1) } }\n", "down"),
        "the pure down, which reaches itself"
    );
    // A form that is not compiled yet.
    assert_eq!(why("pure long(a: Text) -> Int { a.length() }\n", "long"), "an expression that is a method");
}

#[test]
fn a_pure_that_calls_one_of_the_evaluator_s_is_the_evaluator_s_for_the_same_reason() {
    let source = "pure twice(a: Float) -> Float { a * 2.0 }\npure again(a: Float) -> Float { twice(a) }\n";
    assert_eq!(why(source, "again"), "* of these kinds");
    // And the one beside them that is on the list is compiled all the same.
    let made = compiled(&format!("{source}pure sum(a: Int, b: Int) -> Int {{ a + b }}\n"));
    assert_eq!(made.compiled.iter().map(|pure| pure.name.as_str()).collect::<Vec<_>>(), ["sum"]);
    assert!(!made.module.contains("twice"), "{}", made.module);
}

#[test]
fn a_text_is_written_so_that_no_page_ends_its_script_at_it() {
    let made = compiled("pure tag(a: Text) -> Text { \"</script>{a}\" }\n");
    assert!(made.module.contains("made(\"\" + \"\\u003c/script>\" + H(a0))"), "{}", made.module);
}
