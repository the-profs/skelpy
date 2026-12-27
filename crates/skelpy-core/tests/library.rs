//! The library of the kinds of values (docs/design/library.md): what each method gives, at the ends of its kind too, and
//! why one stops.

use skelpy_core::check::compile::compile;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;

// What an expression gives, as a program writes it, or why it stops. It is the whole of a pure that takes nothing, a
// constant, so what stops it is said as the program is compiled.
fn gives(kind: &str, e: &str) -> String {
    let text = format!("pure p() -> {kind} {{ {e} }}");
    let prog = match parse(&text, None).and_then(compile) {
        Ok(prog) => prog,
        Err(why) => match why.reason.strip_prefix("p takes nothing, and stops whenever it is called: ") {
            Some(stops) => return stops.to_string(),
            None => panic!("{why}\n{text}"),
        },
    };
    let code = Code::new(&prog);
    let func = code.pure("p").expect("a pure p");
    Machine::new()
        .run(&code, func, [], &mut NoHooks, &NoNames)
        .map_or_else(|stop| format!("{stop:?}"), |value| value.written(4_000))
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
        ("Float", "let n: Float = 2.5\n n.clamp(0, 1)", "1.0"),
        ("Int", "3.clamp(5, 5)", "5"),
    ]);
    all_stop(&[("Int", "3.clamp(5, 1)", "clamp takes the least and then the most, and 5 is more than 1")]);
}

#[test]
fn an_amount_and_a_length_of_time_are_held_between_two() {
    all_give(&[
        ("(Money[eur], Money[eur])", "((-3 eur).abs(), 3 eur.clamp(5 eur, 9 eur))", "(3 eur, 5 eur)"),
        ("(Duration, Duration)", "((-90.min).abs(), 90.min.clamp(1.min, 1.hour))", "(90.min, 1.hour)"),
    ]);
    all_stop(&[
        ("Duration", "1.s.clamp(5.s, 1.s)", "clamp takes the least and then the most"),
        ("Duration", "(1.ms * (0 - 9_223_372_036_854_775_807) - 1.ms).abs()", "abs gives a number outside 64 bits"),
    ]);
}

#[test]
fn a_time_is_taken_to_a_step_of_it() {
    all_give(&[
        ("Duration", "(44.hours + 7.min + 13.s + 925.ms).floor(1.min)", "1.day + 20.hours + 7.min"),
        ("Duration", "(44.hours + 7.min + 13.s + 925.ms).ceil(1.min)", "1.day + 20.hours + 8.min"),
        ("(Duration, Duration)", "((-90.s).floor(1.min), (-90.s).ceil(1.min))", "(-2.min, -1.min)"),
        ("(Duration, Duration)", "(2.min.floor(1.min), 2.min.ceil(1.min))", "(2.min, 2.min)"),
        ("Option[TimeOfDay]", "some(TimeOfDay.parse(\"13:22:43.075\")?.floor(1.min))", "some(\"13:22\")"),
        ("Option[TimeOfDay]", "some(TimeOfDay.parse(\"23:59\")?.floor(2.days))", "some(\"00:00\")"),
        ("Time", "Time.of_unix(1_766_655_133).floor(5.min)", "2025-12-25T09:30:00.000Z"),
        ("Time", "Time.of_unix(1_766_655_133).ceil(5.min)", "2025-12-25T09:35:00.000Z"),
        ("Time", "(Time.epoch - 1.ms).floor(1.day)", "1969-12-31T00:00:00.000Z"),
    ]);
    all_stop(&[
        ("Duration", "1.min.floor(0.s)", "floor takes a step longer than 0s"),
        ("Duration", "1.min.ceil(-1.s)", "ceil takes a step longer than 0s"),
        ("Duration", "(1.ms * 9_223_372_036_854_775_807).ceil(1.day)", "ceil gives a number outside 64 bits"),
    ]);
}

#[test]
fn a_map_and_a_set_have_a_first_and_a_last() {
    all_give(&[
        ("Option[(Text, Int)]", "[\"b\": 2, \"a\": 1].first()", "some((\"a\", 1))"),
        ("Option[(Text, Int)]", "[\"b\": 2, \"a\": 1].last()", "some((\"b\", 2))"),
        ("Option[Int]", "Set.of([3, 9, 1]).last()", "some(9)"),
        ("Option[Int]", "let none_of: Set[Int] = Set.of([])\n none_of.first()", "none"),
    ]);
}

#[test]
fn a_number_is_written_in_groups_and_in_a_base() {
    all_give(&[
        ("Text", "1234567.grouped(\",\")", "\"1,234,567\""),
        (
            "(Text, Text, Text)",
            "((-1234).grouped(\".\"), (-123).grouped(\".\"), 0.grouped(\".\"))",
            "(\"-1.234\", \"-123\", \"0\")",
        ),
        ("Text", "1234567.5.grouped(2, \".\", \",\")", "\"1.234.567,50\""),
        // Half of the last place goes to the even one, as with `fixed`.
        ("(Text, Text)", "(0.005.grouped(2, \",\", \".\"), 0.005.fixed(2))", "(\"0.00\", \"0.00\")"),
        ("Text", "let n: Float = -0.001\n n.grouped(1, \",\", \".\")", "\"0.0\""),
        ("(Text, Text)", "((-255).in_base(16), 0.in_base(2))", "(\"-ff\", \"0\")"),
        ("Text", "(-9223372036854775807 - 1).in_base(2)", &format!("\"-1{}\"", "0".repeat(63))),
        ("(Option[Int], Option[Int])", "(Int.parse(\"-Ff\", 16), Int.parse(\"zz\", 36))", "(some(-255), some(1295))"),
        ("Option[Int]", "Int.parse(\"-8000000000000000\", 16)", "some(-9223372036854775808)"),
        ("Option[Int]", "Int.parse(\"8000000000000000\", 16)", "none"),
        ("(Option[u8], Option[u8])", "(u8.parse(\"11111111\", 2), u8.parse(\"100\", 16))", "(some(255), none)"),
    ]);
    for not_one in ["", "-", "+1", "1_0", "0x1", " 1", "1 ", "2", "1.0"] {
        assert_eq!(gives("Option[Int]", &format!("Int.parse(\"{not_one}\", 2)")), "none", "{not_one:?}");
    }
    all_stop(&[
        ("Text", "5.in_base(1)", "a base is from 2 to 36, and not 1"),
        ("Option[Int]", "Int.parse(\"5\", 37)", "a base is from 2 to 36, and not 37"),
    ]);
}

#[test]
fn a_text_is_asked_by_its_characters_and_what_is_outside_it_is_not_there() {
    all_give(&[
        ("(Text, Text, Text)", "(\"héy\".take(2), \"héy\".take(9), \"héy\".take(-1))", "(\"hé\", \"héy\", \"\")"),
        ("(Text, Text, Text)", "(\"héy\".skip(2), \"héy\".skip(9), \"héy\".skip(-1))", "(\"y\", \"\", \"héy\")"),
        ("(Text, Text)", "(\"日本語\".slice(1, 2), \"日本語\".slice(-3, 99))", "(\"本\", \"日本語\")"),
        ("(Text, Text)", "(\"abc\".slice(2, 1), \"\".slice(0, 1))", "(\"\", \"\")"),
        ("Text", "\"abc\".slice(1, 9223372036854775807)", "\"bc\""),
        ("(List[Text], List[Text])", "(\"é😀\".chars(), \"\".chars())", "([\"é\", \"😀\"], [])"),
        (
            "(List[Int], Option[Text])",
            "(\"é😀\".codes(), Text.of_codes([233, 128512]))",
            "([233, 128512], some(\"é😀\"))",
        ),
        ("(Option[Text], Option[Text])", "(Text.of_codes([55296]), Text.of_codes([-1]))", "(none, none)"),
        ("(Option[Int], Option[Int])", "(\"è una\".index_of(\"una\"), \"è una\".index_of(\"z\"))", "(some(2), none)"),
        ("(Text, Text)", "(\"ab\".repeat(3), \"ab\".repeat(-1))", "(\"ababab\", \"\")"),
        ("(Text, Text)", "(\"7\".pad_start(3, \"0\"), \"é\".pad_end(3))", "(\"007\", \"é  \")"),
        ("(Text, Text)", "(\"1\".pad_start(6, \"abc\"), \"long\".pad_start(2))", "(\"abcab1\", \"long\")"),
        ("Text", "\"1\".pad_start(6, \"\")", "\"1\""),
    ]);
    all_stop(&[
        ("Text", "\"ab\".repeat(9223372036854775807)", "at most 16.mib"),
        ("Text", "\"a\".pad_end(9223372036854775807, \"é\")", "at most 16.mib"),
    ]);
}

#[test]
fn a_text_is_parted_and_put_together_by_a_text_as_by_a_pattern() {
    for part in ["\",\"", "r\",\""] {
        all_give(&[
            ("List[Text]", &format!("\",a,,b\".split({part})"), "[\"\", \"a\", \"\", \"b\"]"),
            ("List[Text]", &format!("\"\".split({part})"), "[\"\"]"),
            ("Option[(Text, Text)]", &format!("\"a,b,c\".split_once({part})"), "some((\"a\", \"b,c\"))"),
            ("Option[(Text, Text)]", &format!("\"abc\".split_once({part})"), "none"),
            ("Text", &format!("\"a,b,c\".replace({part}, \"é\")"), "\"aébéc\""),
            ("Option[Int]", &format!("\"é,b\".index_of({part})"), "some(1)"),
            ("Bool", &format!("\"é,b\".contains({part})"), "true"),
        ]);
    }
    // What is empty is found before each character and after the last, and parts no text at its ends.
    for part in ["\"\"", "r\"\"", "r\"x*\""] {
        all_give(&[
            ("List[Text]", &format!("\"aé\".split({part})"), "[\"a\", \"é\"]"),
            ("List[Text]", &format!("\"\".split({part})"), "[]"),
            ("Text", &format!("\"aé\".replace({part}, \"-\")"), "\"-a-é-\""),
        ]);
    }
    all_give(&[
        ("List[Text]", "\"a\\nb\\r\\n\\nc\\n\".lines()", "[\"a\", \"b\", \"\", \"c\"]"),
        ("List[Text]", "\"\".lines()", "[]"),
    ]);
}

#[test]
fn what_a_pattern_finds_is_its_text_or_what_its_groups_take() {
    all_give(&[
        ("List[Text]", "\"a1b22\".find_all(r\"\\d+\")", "[\"1\", \"22\"]"),
        ("Option[Text]", "\"k=v\".find(r\"=(.)\")", "some(\"v\")"),
        ("List[(Text, Text)]", "\"a=1 b=2\".find_all(r\"(\\w)=(\\d)\")", "[(\"a\", \"1\"), (\"b\", \"2\")]"),
        // A group that a match may not go through is an Option.
        ("List[(Text, Option[Text])]", "\"ab1\".find_all(r\"([a-z])(\\d)?\")", "[(\"a\", none), (\"b\", some(\"1\"))]"),
        ("Option[(Option[Text], Option[Text])]", "\"b\".find(r\"(a)|(b)\")", "some((none, some(\"b\")))"),
        ("(Bool, Bool)", "(\"12\".matches(r\"\\d\"), \"12\".matches(r\"\\d+\"))", "(false, true)"),
        ("Text", "\"a1b22\".replace_by(r\"\\d+\", |n| \"<{n.length()}>\")", "\"a<1>b<2>\""),
        ("Text", "\"k=v\".replace_by(r\"(\\w)=(\\w)\", |(k, v)| \"{v}={k}\")", "\"v=k\""),
        ("Text", "\"abc\".replace_by(r\"\\d\", |n| \"?\")", "\"abc\""),
    ]);
    all_stop(&[("Text", "\"a\".repeat(4000000).replace(r\"a\", \"12345678\")", "at most 16.mib")]);
}

#[test]
fn a_pattern_is_a_shape_of_a_text() {
    let read = |text: &str| {
        let cases = "match t { r\"\\d+\" -> 1, \"if\" | \"else\" -> 2, r\"[a-z]+\" | r\"_\" -> 3, r\"a.*\" if t.length() > 3 -> 4, _ -> 5 }";
        gives("Int", &format!("let t = \"{text}\"\n {cases}"))
    };
    let read = ["12", "if", "iff", "_", "a--b", "a--", "", "12a"].map(read);
    assert_eq!(read, ["1", "2", "3", "3", "4", "5", "5", "5"]);
    all_give(&[("Bool", "(\"7\", some(\"b\")) is (r\"\\d\", some(r\"[ab]\"))", "true")]);
}
