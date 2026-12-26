//! What a test says it is tried with, `test "..." for all (n: Int, m in 0..n) where n > 3 { ... }`, or `for each (n in
//! [1, 4]) { ... }`: it is read over as many lines as it takes, its words are no words of the language elsewhere, and
//! each mistake in it is said for what it is.

use skelpy_core::check::compile::compile;
use skelpy_core::syntax::parser::parse;

// The reasons of the mistakes of a program, each with its help.
fn mistakes(text: &str) -> Vec<(String, String)> {
    match parse(text, None).and_then(compile) {
        Ok(_) => Vec::new(),
        Err(mistake) => {
            let all = if mistake.all.is_empty() { vec![mistake] } else { mistake.all };
            all.into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
        }
    }
}

const STATE: &str = "record Leg {
  from: Text
  km: Int
}

shared stock: Int = 5

replica copied of stock = 5

secret pin = env(\"PIN\")

pure left() -> Int {
  stock
}

pure is_even(n: Int) -> Bool {
  n % 2 == 0
}

effect take(n: Int) -> Int {
  allow anyone
  stock <- stock - n
  stock
}
";

#[test]
fn a_test_says_what_it_is_tried_with() {
    for header in [
        "for all (n: Int)",
        "for all (n: Int, m: Int,)",
        "for all (n: Int, m in 0..n) where m < 3 and is_even(n)",
        "for all (n in [1, 2, 3])",
        "for all (n in (0..9).filter(is_even))",
        "for all (legs: List[Leg], by: Map[Text, (Int, Option[Leg])], said: Result[Leg, Text], sent: Json)",
        "\n  for all (\n    n: Int,\n    m: Int\n  )\n  where n > m\n   and is_even(n)\n",
        "for all (all: Int, where_: Int) where all > where_",
        "for all (_: Int)",
        "for each (n in [1, 2, 3])",
        "for each (n in 1..5, m in [n, n * 2],) where m > 1 and is_even(n)",
        "for each ((n, m) in [(1, 2)], (_, k) in [(n, 1), (m, 2)]) where n < m and k > 0",
        "for each (Leg { from, km: _ } in [Leg { from: \"a\", km: 1 }], c in from.chars())",
        "for all ((n, m): (Int, Int), k in n..m) where n < m",
        "\n  for each (\n    leg in [Leg { from: \"a\", km: 1 }],\n    each in 0..leg.km\n  )\n",
    ] {
        assert_eq!(mistakes(&format!("{STATE}test \"it\" {header} {{ expect stock > 0 }}")), [], "{header}");
    }
    // `all`, `each`, and `where` are names as any other.
    let named = "pure all(where: Int, each: Int) -> Int { where + each }\ntest \"it\" { expect all(2, 1) == 3 }";
    assert_eq!(mistakes(named), []);
}

#[test]
fn each_mistake_in_what_a_test_is_tried_with_is_said_for_what_it_is() {
    let form = "for all (seats: Int, price: Money[eur]) { ... }";
    let each = "for each (seats in [1, 20]) { ... }";
    let said = "a test of more values than one says for all, or for each, and names them";
    let chosen = |name: &str| format!("choose it from values and pures alone, and read {name} on a line of the test");
    let read = |name: &str| format!("{name} is read here, and what a test is tried with is chosen before it starts");
    let made = "take values that it is worked out from, and work it out on a line of the test";
    for (header, reason, help) in [
        ("(n: Int)", said, form),
        ("for some (n: Int)", said, form),
        ("for n in 0..5", said, form),
        ("for all n: Int", "expected the values it is for in parentheses, found n", form),
        ("for all ()", "expected the values it is for in parentheses, found )", form),
        ("for each n in 0..5", "expected the values it is for in parentheses, found n", each),
        (
            "for each (n: Int)",
            "for each goes through a list, and n names a kind",
            "n in [...], or for all (n: ...), which chooses some",
        ),
        (
            "for each ((n, m): (Int, Int))",
            "for each goes through a list, and (n, m) names a kind",
            "(n, m) in [...], or for all ((n, m): ...), which chooses some",
        ),
        ("for each ((n, m) in [1])", "(n, m) is not a shape of Int", ""),
        (
            "for each (some(n) in [some(1)])",
            "some(n) may not be what is there, and a name is given to what always is",
            "ask for it with a match, or with is: if found is some(n) { ... }",
        ),
        ("for each ((n, m) in [(1, stock)])", &read("stock"), &chosen("stock")),
        ("for each ((n, m) in [(1, 2)], k in [n, stock])", &read("stock"), &chosen("stock")),
        (
            "for each ((n, m) in [(1, 2)], (m, _) in [(1, 2)])",
            "m is already made here, and a parameter of that name would hide it",
            "use another name for the parameter",
        ),
        (
            "for each ((n, stock) in [(1, 2)])",
            "stock is already a shared, and a variable of that name would hide it",
            "use another name for the variable",
        ),
        ("for each (n)", "expected what n is one of, found )", "a list, n in [1, 20]"),
        ("for each (n in 5)", "expected a List, found Int", ""),
        ("for each (n in [stock])", &read("stock"), &chosen("stock")),
        ("for each (n in [1, 2]) where n", "expected Bool, found Int", "n > 0, whether there is any"),
        ("for all (n)", "expected what n is one of, found )", "its kind, n: Int, or a list, n in 1..20"),
        ("for all (n Int)", "expected what n is one of, found Int", "its kind, n: Int, or a list, n in 1..20"),
        ("for all (n in stock)", &read("stock"), &chosen("stock")),
        ("for all (n in 0..left())", &read("stock"), &chosen("stock")),
        ("for all (n: Int) where copied > n", &read("copied"), &chosen("copied")),
        ("for all (n: Text) where pin.verify(n)", &read("pin"), &chosen("pin")),
        (
            "for all (n: Int) where take(n) > 2",
            "take is an effect, and it is called on a line of its own",
            "let x = take(...), and use x",
        ),
        ("for all (f: pure(Int) -> Int)", "no value of pure(Int) -> Int is made for a test", made),
        ("for all (f: List[Option[pure(Int) -> Int]])", "no value of pure(Int) -> Int is made for a test", made),
        ("for all (f: Replica[Int])", "no value of Replica[Int] is made for a test", made),
        (
            "for all (n: Int, n: Text)",
            "n is already made here, and a parameter of that name would hide it",
            "use another name for the parameter",
        ),
        (
            "for all (stock: Int)",
            "stock is already a shared, and a parameter of that name would hide it",
            "use another name for the parameter",
        ),
        ("for all (n: Int) where n", "expected Bool, found Int", "n > 0, whether there is any"),
        ("for all (n in 5)", "expected a List, found Int", ""),
        ("for all (m in 0..n, n: Int)", "unknown name n", ""),
        ("for all (n: Leg) where n.miles > 3", "Leg has no field miles", ""),
        ("for all (n: List)", "List says what it holds, List[...]", "List[Kind], with the kind it holds"),
    ] {
        let found = mistakes(&format!("{STATE}test \"it\" {header} {{ expect stock > 0 }}"));
        assert_eq!(found, [(reason.to_string(), help.to_string())], "{header}");
    }
}
