//! The library of the kinds of values (docs/design/library.md): what each method gives, at the ends of its kind too, and
//! why one stops.

use skelpy_core::check::compile::compile;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;

// What an expression gives, as a program writes it, or why it stops.
fn gives(kind: &str, e: &str) -> String {
    let text = format!("pure p() -> {kind} {{ {e} }}");
    let prog = parse(&text, None).and_then(compile).unwrap_or_else(|why| panic!("{why}\n{text}"));
    let code = Code::new(&prog);
    let func = code.pure("p").expect("a pure p");
    Machine::new()
        .run(&code, func, [], &mut NoHooks, &NoNames)
        .map_or_else(|stop| format!("{stop:?}"), |value| value.show())
}

fn all_give(all: &[(&str, &str, &str)]) {
    for (kind, e, want) in all {
        assert_eq!(gives(kind, e), *want, "{e}");
    }
}

fn all_stop(all: &[(&str, &str, &str)]) {
    for (kind, e, why) in all {
        let gave = gives(kind, e);
        assert!(gave.contains(why), "{e}: {gave}");
    }
}

#[test]
fn a_whole_number_is_taken_to_a_power() {
    all_give(&[
        ("Int", "2.pow(10)", "1024"),
        ("Int", "(-3).pow(3)", "-27"),
        ("Int", "0.pow(0)", "1"),
        ("Int", "1.pow(9223372036854775807)", "1"),
        ("Int", "(-2).pow(63)", "-9223372036854775808"),
        ("u8", "let n: u8 = 3\n n.pow(5)", "243"),
        ("Decimal", "1.5.pow(3)", "3.375"),
        ("Decimal", "0.1.pow(4)", "0.0001"),
        ("Float", "let n: Float = 2\n n.pow(0.5)", "1.4142135623730951"),
    ]);
    all_stop(&[
        ("Int", "2.pow(63)", "pow"),
        ("Int", "2.pow(-1)", "a number is taken to a power of 0 or more, and not of -1"),
        ("u8", "let n: u8 = 2\n n.pow(8)", "pow"),
        ("Decimal", "1.1.pow(100)", "pow"),
    ]);
}

#[test]
fn what_is_left_by_modulo_has_the_sign_of_what_divides() {
    all_give(&[
        ("(Int, Int)", "((-7).modulo(3), (-7) % 3)", "(2, -1)"),
        ("(Int, Int)", "(7.modulo(-3), 7 % (-3))", "(-2, 1)"),
        ("(Int, Int)", "(6.modulo(3), (-6).modulo(3))", "(0, 0)"),
        ("Int", "(-9223372036854775807 - 1).modulo(-1)", "0"),
        ("Int", "9223372036854775807.modulo(-9223372036854775807 - 1)", "-1"),
        ("u8", "let n: u8 = 200\n n.modulo(7)", "4"),
        ("Float", "let n: Float = -0.5\n n.modulo(2)", "1.5"),
    ]);
    all_stop(&[("Int", "7.modulo(0)", "division by zero")]);
}

#[test]
fn a_number_is_held_between_two() {
    all_give(&[
        ("(Int, Int, Int)", "(15.clamp(0, 10), (-4).clamp(0, 10), 4.clamp(0, 10))", "(10, 0, 4)"),
        ("Decimal", "1.25.clamp(0.5, 1)", "1"),
        ("Float", "let n: Float = 2.5\n n.clamp(0, 1)", "1"),
        ("Int", "3.clamp(5, 5)", "5"),
    ]);
    all_stop(&[("Int", "3.clamp(5, 1)", "clamp takes the least and then the most, and 5 is more than 1")]);
}
