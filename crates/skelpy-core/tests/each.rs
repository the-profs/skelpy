//! What is asked of each value of a list (docs/design/library.md): what each method gives, that a chain of them goes over
//! the list once and stops as soon as what it gives is known, the kinds that a function is given and gives, and what is
//! said of each mistake.

use skelpy_core::check::compile::compile;
use skelpy_core::errors::CompileError;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;

const PIECES: &str = "
enum Color { White, Black }
record Piece { id: Id, name: Text, worth: Int, color: Color }
pure heavy(piece: Piece) -> Bool { piece.worth > 4 }
";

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

// Each mistake of a program, what it says and what it says to write.
fn mistakes(text: &str) -> Vec<(String, String)> {
    let Err(first): Result<_, CompileError> = parse(text, None).and_then(compile) else { return Vec::new() };
    first.into_each().into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
}

#[test]
fn each_method_gives_one_thing_of_a_list() {
    for (kind, e, want) in [
        ("List[Int]", "[1, 2, 3, 4].filter(|n| n % 2 == 0)", "[2, 4]"),
        ("List[Text]", "[1, 2].map(|n| \"no. {n}\")", "[no. 1, no. 2]"),
        ("Option[Int]", "[1, 5, 7].find(|n| n > 4)", "some(5)"),
        ("Option[Int]", "[1, 5, 7].find(|n| n > 7)", "none"),
        ("(Bool, Bool)", "([1, 5].any(|n| n > 4), [1, 5].all(|n| n > 4))", "(true, false)"),
        ("(Int, Int)", "([1, 5, 7].count(|n| n > 4), [1, 5, 7].length())", "(2, 3)"),
        ("(Int, Int)", "([1, 5].sum(), [1, 5].sum(|n| n * n))", "(6, 26)"),
        ("(Option[Int], Option[Int])", "([1, 5].mean(), [1, 5].mean(|n| n * 2))", "(some(3), some(6))"),
        ("Text", "[\"a\", \"b\"].fold(\"\", |all, one| one + all)", "ba"),
        (
            "(Option[Text], Option[Text])",
            "([\"oak\", \"fir\"].first(), [\"oak\", \"fir\"].last())",
            "(some(oak), some(fir))",
        ),
        // The first of those that are the least, and the last of those that are the most.
        ("Option[(Int, Text)]", "[(1, \"a\"), (0, \"b\"), (0, \"c\")].min_by(|(n, _)| n)", "some((0, b))"),
        ("Option[(Int, Text)]", "[(1, \"a\"), (1, \"b\"), (0, \"c\")].max_by(|(n, _)| n)", "some((1, b))"),
    ] {
        assert_eq!(gives(kind, e), want, "{e}");
    }
}

#[test]
fn of_an_empty_list_each_gives_what_nothing_is() {
    for (kind, e, want) in [
        ("(Bool, Bool)", "(none_of().any(|n| n > 0), none_of().all(|n| n > 0))", "(false, true)"),
        ("(Int, Int)", "(none_of().count(|n| n > 0), none_of().sum())", "(0, 0)"),
        ("(Option[Int], Option[Int])", "(none_of().mean(), none_of().min_by(|n| n))", "(none, none)"),
        ("(Int, Option[Int])", "(none_of().fold(7, |all, n| all + n), none_of().find(|n| n > 0))", "(7, none)"),
    ] {
        let e = format!("{e} }}\npure none_of() -> List[Int] {{ []");
        assert_eq!(gives(kind, &e), want, "{e}");
    }
    // A sum of nothing is the zero of its kind.
    for (kind, want) in [("Decimal", "0"), ("Float", "0"), ("u8", "0"), ("Money[eur]", "EUR 0.00"), ("Duration", "0s")]
    {
        let e = format!("nothing().sum(|one| one) }}\npure nothing() -> List[{kind}] {{ []");
        assert_eq!(gives(kind, &e), want, "{kind}");
    }
}

#[test]
fn a_chain_goes_over_its_list_once_each_value_through_all_of_it_before_the_next() {
    let stops = "division by zero";
    for (kind, e, want) in [
        // The value after the one found is not worked out, so what would stop there does not.
        ("Option[Int]", "[2, 0].map(|n| 10 / n).find(|n| n > 4)", "some(5)"),
        ("Option[Int]", "[2, 0].map(|n| 10 / n).first()", "some(5)"),
        ("Bool", "[2, 0].map(|n| 10 / n).any(|n| n > 4)", "true"),
        ("Bool", "[20, 0].map(|n| 10 / n).all(|n| n > 4)", "false"),
        ("Option[Int]", "[2, 0].map(|n| 10 / n).find(|n| n > 5)", stops),
        ("Option[Int]", "[2, 0].map(|n| 10 / n).last()", stops),
        ("Int", "[2, 0].map(|n| 10 / n).length()", stops),
        // One left out goes no further.
        ("Int", "[2, 0].filter(|n| n > 0).sum(|n| 10 / n)", "5"),
        ("List[Int]", "[0, 1, 2].map(|n| n + 1).filter(|n| n > 1).map(|n| n * n)", "[4, 9]"),
        // A list under a name was worked out whole.
        ("Option[Int]", "let all = [2, 0].map(|n| 10 / n)\n all.first()", stops),
    ] {
        let gave = gives(kind, e);
        assert!(if want == stops { gave.contains(want) } else { gave == want }, "{e}: {gave}");
    }
}

#[test]
fn a_loop_goes_over_a_chain_as_it_asks_for_the_next_value() {
    for (e, want) in [
        ("var out = 0\n for n in [3, 0].map(|n| 6 / n) { out = out + n\n break }\n out", "2"),
        // What a function reads of a var that the lines change is read before them all.
        (
            "var least = 1\n var out = 0\n for n in [1, 2, 3].filter(|n| n > least) { least = 9\n out = out + n }\n out",
            "5",
        ),
        ("var out = 0\n for n in [1, 2, 3].filter(|n| n > 1).map(|n| n * 10) { out = out + n }\n out", "50"),
    ] {
        assert_eq!(gives("Int", e), want, "{e}");
    }
}

#[test]
fn a_return_and_a_question_mark_end_the_function_they_are_in() {
    for (kind, e, want) in [
        ("List[Int]", "[1, 2, 3].map(|n| { if n == 2 { return 0 }\n n * 10 })", "[10, 0, 30]"),
        ("Int", "[1, 2, 3].count(|n| { if n == 2 { return false }\n n > 1 })", "1"),
        ("Int", "[1, 2, 3].fold(0, |all, n| { if n == 2 { return all }\n all + n })", "4"),
        ("List[Option[Int]]", "[[1], []].map(|xs| some(xs.first()? + 1))", "[some(2), none]"),
    ] {
        assert_eq!(gives(kind, e), want, "{e}");
    }
}

#[test]
fn a_function_is_written_or_named_and_takes_a_shape() {
    for (kind, e, want) in [
        ("Int", "[(1, 2), (3, 4)].sum(|(a, b)| a * b)", "14"),
        ("Int", "[1, 2].fold(0, more) }\npure more(a: Int, b: Int) -> Int { a + b", "3"),
        ("List[Int]", "[1, 2].map(twice) }\npure twice(n: Int) -> Int { n * 2", "[2, 4]"),
        ("Int", "let odd = |n: Int| n % 2 == 1\n [1, 2, 3].filter(odd).sum()", "4"),
        (
            "Int",
            "of([1, 2, 3], |n| n > 1) }\npure of(xs: List[Int], test: pure(Int) -> Bool) -> Int { xs.count(test)",
            "2",
        ),
        ("Decimal", "[1.5, 2.25].sum(|n| n)", "3.75"),
        ("Decimal", "[1, 2].fold(0, |all, n| all + Decimal.of(n))", "3"),
    ] {
        assert_eq!(gives(kind, e), want, "{e}");
    }
    assert_eq!(
        mistakes(&format!("{PIECES}pure of(all: List[Piece]) -> Int {{ all.filter(heavy).sum(|p| p.worth) }}")),
        []
    );
}

#[test]
fn a_mistake_says_what_to_write() {
    for (kind, e, why, help) in [
        ("Int", "[1].count()", "count says which it counts, and length how many there are", "[1].length()"),
        (
            "Int",
            "[1].length(|n| n > 1)",
            "length says how many there are, and count which it counts",
            "[1].count(|n| n > 1)",
        ),
        (
            "Option[Int]",
            "[1].first(|n| n > 1)",
            "first gives the first of all, and find the first that its function says yes of",
            "[1].find(|n| n > 1)",
        ),
        ("Option[Int]", "[1].last(|n| n > 1)", "last takes nothing, found 1 argument", "[1].filter(|n| n > 1).last()"),
        ("List[Int]", "[1].filter(|n| n)", "the function returns Bool, found Int", "n > 0, whether there is any"),
        ("Int", "[1].sum(|n| \"a\")", "sum adds numbers, Money, or Durations, and this is Text", ""),
        ("Option[Text]", "[\"a\"].mean()", "mean is of numbers, Money, or Durations, and this is Text", ""),
        ("Int", "[1].fold(0, |all, n| \"a\")", "a fold starts from Int and goes on with Text", ""),
        ("Int", "[1].fold(0)", "fold takes a value and pure(a value, Int) -> a value, found 1 argument", ""),
        (
            "Option[Bool]",
            "[true].min_by(|b| b)",
            "Key of min_by is a kind that has Ordered, and Bool has none",
            "what is put in order is a number, an amount, a time of any kind, and a Text",
        ),
        ("Int", "sum([1])", "unknown pure sum", "sum is asked of List[Int]: [1].sum()"),
        (
            "Int",
            "[1].map { n in n + 1 }.sum()",
            "a function is written with what it is given between bars",
            "|x| x + 1",
        ),
    ] {
        let found = mistakes(&format!("pure p() -> {kind} {{ {e} }}"));
        assert_eq!(found, [(why.to_string(), help.to_string())], "{e}");
    }
}
