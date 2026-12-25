//! Shapes, one form wherever a value is taken apart: what a case, an `is`, a `let`, a `for`, a function, and the block of
//! a `map` or a `fold` read of one, and what is said of each mistake.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::errors::CompileError;
use skelpy_core::errors::kinds::kind_of;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;

const KINDS: &str = "enum State { Open, Paid, Sent(Text), Late(Int, Option[Text]) }
record Order { id: Int, total: Int, state: State, note: Option[Text] }
record Pair { left: (Int, Int), right: Order }
record Page[T] { rows: List[T], next: Option[Int] }
pure order(total: Int, state: State) -> Order { Order { id: 1, total: total, state: state, note: none } }
";

fn program(text: &str) -> Result<Program, CompileError> {
    parse(&format!("{KINDS}{text}"), None).and_then(compile)
}

// What the pure `p` of a program, which takes nothing, gives.
fn gives(text: &str) -> String {
    let prog = program(text).unwrap_or_else(|why| panic!("{why}\n{text}"));
    let code = Code::new(&prog);
    let func = code.pure("p").expect("a pure p");
    Machine::new().run(&code, func, std::iter::empty(), &mut NoHooks, &NoNames).expect("it runs").show()
}

// What is wrong with a program.
fn mistake(text: &str) -> CompileError {
    program(text).err().unwrap_or_else(|| panic!("no mistake in {text}"))
}

#[test]
fn an_is_asks_what_a_case_of_a_match_does() {
    for (asked, of, gives_) in [
        ("s is Paid | Open", "Open", "true"),
        ("s is Paid | Open", "Sent(\"a\")", "false"),
        ("s is Sent", "Sent(\"a\")", "true"),
        ("s is Sent(\"a\") | Late(3, _)", "Late(3, none)", "true"),
        ("s is Sent(\"a\") | Late(3, _)", "Late(4, none)", "false"),
        ("s is Late(n, some(why)) and n == why.length()", "Late(2, some(\"ab\"))", "true"),
        ("s is Late(n, some(why)) and n == why.length()", "Late(2, none)", "false"),
        ("not (s is Late(_, none))", "Late(2, none)", "false"),
        ("(s, 3) is (Open, 2 | 3)", "Open", "true"),
        ("(s, order(4, s)) is (Late, Order { state: Late(2, _), total })", "Late(2, none)", "true"),
        ("order(4, s) is (Order { state: Late(2, _), total }) and total == 4", "Late(2, none)", "true"),
        ("some(s) is Paid | Open", "Paid", "true"),
        ("some(s) is some(Late(n, _)) and n > 1", "Late(2, none)", "true"),
        ("[s].first() is none | some(Paid)", "Paid", "true"),
    ] {
        let text = format!("pure asked(s: State) -> Bool {{ {asked} }}\npure p() -> Bool {{ asked({of}) }}");
        assert_eq!(gives(&text), gives_, "{asked} of {of}");
    }
}

#[test]
fn what_an_is_names_is_read_where_it_holds() {
    let text = "pure said(o: Order) -> Text {
          if o is (Order { state: Sent(to) | Late(_, some(to)), total }) { \"{to}\" } else { \"\" }
        }";
    assert!(mistake(text).reason.starts_with("to is named in a part of a shape"));
    let text = "pure said(o: Order) -> Text {
          if o is (Order { state: Sent(to), total }) and total > 1 { return \"{to} {total}\" }
          var left = o.total
          while (left, o.state) is (3 | 4, Paid) { left = left - 1 }
          \"{left}\"
        }
        pure p() -> (Text, Text, Text) { (said(order(2, Sent(\"me\"))), said(order(1, Sent(\"me\"))), said(order(4, Paid))) }";
    assert_eq!(gives(text), "(me 2, 1, 2)");
}

#[test]
fn a_tag_alone_and_an_ok_alone_take_whatever_they_hold() {
    let text = "pure read(s: State) -> Int { match s { Open | Paid -> 0, Late(n, some) -> n, Late -> 7, Sent -> 1 } }
        pure done(r: Result[Int, Text]) -> Bool { match r { ok -> true, err -> false } }
        pure p() -> (List[Int], Bool, Bool) {
          (map([Open, Late(3, some(\"a\")), Late(3, none), Sent(\"b\")]) { s in read(s) }, done(ok(1)), done(err(\"no\")))
        }";
    assert_eq!(gives(text), "([0, 3, 7, 1], true, false)");
}

#[test]
fn a_name_goes_where_a_shape_that_always_holds_does() {
    for (body, gives_) in [
        ("let ((a, b), _) = ((1, 2), \"x\")\n a * 10 + b", "12"),
        ("let Order { total, state: s } = order(3, Paid)\n if s is Paid { total } else { 0 }", "3"),
        ("let Page { rows, next: _ } = Page { rows: [4, 5], next: none }\n rows.length()", "2"),
        (
            "var all = 0\n for Pair { left: (a, b), right: Order { total } } in [Pair { left: (1, 2), right: order(4, Open) }] { all = all + a + b + total }\n all",
            "7",
        ),
        ("sum([order(3, Paid), order(4, Open)]) { Order { total, state } in total where state is Paid | Sent }", "3"),
        ("[order(3, Paid), order(4, Open)].filter(|Order { total }| total > 3).length()", "1"),
        ("let (n, all) = fold([5, 6], (0, 0)) { (n, all), x in (n + 1, all + x) }\n n * 100 + all", "211"),
        ("fold([(1, 2), (3, 4)], (0, 0)) { (a, b), (c, d) in (a + d, b + c) }.0", "6"),
        // The name of a part again, in a `let` inside, is what it is bound to there.
        ("sum([(1, 2)]) { (a, b) in let a = a + b\n a + sum([10]) { c in b + c } }", "15"),
    ] {
        assert_eq!(gives(&format!("pure p() -> Int {{ {body} }}")), gives_, "{body}");
    }
}

#[test]
fn the_lines_after_a_let_with_an_else_read_what_it_names() {
    for (body, gives_) in [
        ("let some(n) = [4, 5].first() else { return 0 }\n n * 2", "8"),
        ("let some(n) = [4][3] else { return 0 }\n n * 2", "0"),
        ("let Late(n, some(why)) = order(3, Late(2, some(\"abc\"))).state else { return 0 }\n n + why.length()", "5"),
        ("let Late(n, some(why)) = order(3, Late(2, none)).state else { return 0 }\n n + why.length()", "0"),
        ("let Order { state: Sent(to), total } = order(3, Sent(\"me\")) else { return 0 }\n total + to.length()", "5"),
        ("let (3, n) = (3, 7) else { return 0 }\n n", "7"),
        // One after another, each read by the next, and a name taken again.
        ("let some(n) = some(1) else { return 0 }\n let ok(n) = some(n + 1).or_err(\"no\") else { return 1 }\n n", "2"),
        // Of a loop, whose turn it ends, or which it ends; the lines after the loop read none of it.
        (
            "var all = 0\n for one in [some(1), none, some(3)] { let some(n) = one else { continue }\n all = all + n }\n all",
            "4",
        ),
        (
            "var all = 0\n for one in [some(1), none, some(3)] { let some(n) = one else { break }\n all = all + n }\n all",
            "1",
        ),
        // Of the lines of a function, which it ends, and of those of a `map`, of which it ends the pure.
        ("[some(1), none].filter(|one| { let some(n) = one else { return false }\n n == 1 }).length()", "1"),
        ("sum([some(1), none]) { one in let some(n) = one else { return 9 }\n n }", "9"),
        // An `else` may do more than leave, and leave in more ways than one.
        (
            "var tried = 0\n for one in [none, some(5)] { let some(n) = one else { tried = tried + 1\n if tried > 3 { break } else { continue } }\n return n + tried }\n 0",
            "6",
        ),
    ] {
        assert_eq!(gives(&format!("pure p() -> Int {{ {body} }}")), gives_, "{body}");
    }
}

#[test]
fn a_mistake_of_a_let_with_an_else_says_what_to_write() {
    for (body, says, help) in [
        (
            "let n = o.note else { return true }\n n == \"\"",
            "n is given what is there, whatever it is, and an else is of a shape that may not be",
            "let some(n) = o.note else { ... }",
        ),
        (
            "let some(n) = o.note else { false }\n n == \"\"",
            "the lines after this let read what it names, and its else goes on to them",
            "end its lines with a return, or in a loop with a continue or a break",
        ),
        (
            "let some(n) = o.note else { if o.id == 1 { return true } }\n n == \"\"",
            "the lines after this let read what it names, and its else goes on to them",
            "end its lines with a return, or in a loop with a continue or a break",
        ),
        (
            "let Order { id } = o else { return true }\n id == 1",
            "Order { id } is what is always there, and this else is never reached",
            "let Order { id } = o",
        ),
        (
            "let Only(n) = Only(1) else { return true }\n n == 1",
            "no value is left for this else, as Only(n) takes every one",
            "a match with one case: Only(n) -> ...",
        ),
        (
            "match o.note { some(_) -> let some(n) = o.note else { return true }, none -> false }",
            "a let with an else is for the lines after it, and this case is one line",
            "write its lines between braces: Paid -> { ... }",
        ),
        ("let some(n) = o.state else { return true }\n n == 1", "some(n) is not a shape of State", ""),
        ("let some(n) = o.note else { return true }", "these lines give no value", ""),
        ("let some(n) = o.note else { return n == \"\" }\n n == \"\"", "unknown name n", ""),
    ] {
        let wrong = mistake(&format!("enum One {{ Only(Int) }}\npure p(o: Order) -> Bool {{ {body} }}"));
        assert_eq!((wrong.reason.as_str(), wrong.all.len().max(1)), (says, 1), "{body}");
        assert!(help.is_empty() || wrong.help.as_deref() == Some(help), "{body}\n{:?}", wrong.help);
        assert!(kind_of(says).is_some(), "{says} has no page");
    }
}

#[test]
fn a_mistake_of_a_shape_says_what_to_write() {
    const NAMED: &str = "may not be what is there, and a name is given to what always is";
    for (body, says, help) in [
        (
            "o.state is found",
            "found takes whatever is there, and asks nothing",
            "o.state == found, or let found = o.state",
        ),
        ("o.state is _", "_ takes whatever is there, and asks nothing", "take it out"),
        ("(o, 1) is (a, _)", "(a, _) takes whatever is there, and asks nothing", "let (a, _) = (o, 1)"),
        ("o.total is 3", "is asks for a shape, and 3 is a value", "o.total == 3"),
        ("o.total is o.id", "o.id is a value, and not a shape", ""),
        (
            "o is Order { state: Paid }",
            "what is asks of a record is between parentheses, as a brace after is opens a block",
            "o is (Order { state: Paid })",
        ),
        ("o is (Pair { left: (1, _) })", "Pair { left: (1, _) } is not a shape of Order", ""),
        ("o is (Order { ttal: 3 })", "Order has no field ttal", "did you mean `total`?"),
        ("o.note is \"a\" | none", "\"a\" is not a shape of Option[Text]", "some(\"a\")"),
        ("o.state is Paid | Shipped", "unknown tag Shipped", ""),
        ("(1, 2) is (1, 2, 3)", "(1, 2, 3) takes a tuple of 3, and this is (Int, Int)", "(_, _)"),
        ("o is (Order { total: 1, total: 2 })", "total is written twice in a shape", ""),
        ("(1, 2) is (a, 1 | a)", "a is named in a part of a shape that may not be the one that holds", ""),
        ("let (a, b, c) = (1, 2)\n a == 1", "(a, b, c) takes a tuple of 3, and this is (Int, Int)", "(_, _)"),
        ("let Pair { left } = o\n true", "Pair { left } is not a shape of Order", ""),
        ("let Pair { id } = o\n true", "Pair { id } is not a shape of Order", "Order { id }"),
        ("let some(x) = o.note\n true", &format!("some(x) {NAMED}"), "let some(x) = o.note else { ... }"),
        (
            "let Order { state: Paid, id } = o\n id == 1",
            &format!("Paid {NAMED}"),
            "let Order { state: Paid, id } = o else { ... }",
        ),
        (
            "sum([o]) { Order { state: Paid, id } in id } == 1",
            &format!("Paid {NAMED}"),
            "ask for it with a match, or with is: if found is (Order { state: Paid, id }) { ... }",
        ),
        ("let ((a, 1), b) = ((1, 1), 2)\n a == b", &format!("1 {NAMED}"), ""),
        ("let ((a, b), a) = ((1, 1), 2)\n a == b", "a is named twice", ""),
        ("let (a) = 1\n a == 1", "one name is bound without parentheses", "a"),
        ("[o].any(|Pair { left }| left.0 == 1)", "Pair { left } is not a shape of Order", ""),
        ("sum([o]) { Order { ttal } in ttal } == 1", "Order has no field ttal", "did you mean `total`?"),
        (
            "fold([1], (0, 0)) { (a, b, c), x in (a, b) } == (0, 0)",
            "(a, b, c) takes a tuple of 3, and this is (Int, Int)",
            "",
        ),
        ("fold([(1, 2)], (0, 0)) { (a, b), (a, c) in (a, b) } == (0, 0)", "a is named twice", ""),
        // A part of a shape hides no more than a name given alone does.
        (
            "sum([(1, 2)]) { (a, b) in a + sum([10]) { b in b } } == 1",
            "b is already made here, and a map variable of that name would hide it",
            "use another name for the map variable",
        ),
        (
            "[1].any(|n| [(1, 2)].any(|(n, _)| n == 1))",
            "n is already made here, and a function's variable of that name would hide it",
            "",
        ),
        (
            "fold([(1, 2)], 0) { all, (o, _) in all + o } == 1",
            "o is already made here, and a fold variable of that name would hide it",
            "",
        ),
        (
            "[(1, some(2))].any(|(a, b)| b is some(a))",
            "a is already made here, and a held value of that name would hide it",
            "",
        ),
        (
            "sum([(1, 2)]) { (order, _) in order } == 1",
            "order is already a pure, and a map variable of that name would hide it",
            "",
        ),
    ] {
        let wrong = mistake(&format!("pure p(o: Order) -> Bool {{ {body} }}"));
        assert_eq!((wrong.reason.as_str(), wrong.all.len().max(1)), (says, 1), "{body}");
        assert!(help.is_empty() || wrong.help.as_deref() == Some(help), "{body}\n{:?}", wrong.help);
        assert!(kind_of(says).is_some(), "{says} has no page");
    }
}
