//! A record written from another, `Order { ..order, total: 3 }`: what it holds, that the one it is written from is not
//! changed, how it is shown, and what is said of each mistake.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::errors::CompileError;
use skelpy_core::errors::kinds::kind_of;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;

const KINDS: &str = "record Order { id: Int, total: Int, note: Option[Text] }
record Line { id: Int, total: Int, note: Option[Text] }
record Page[T] { rows: List[T], next: Option[Int], size: Int }
record Tree { size: Int, below: List[Tree] }
pure made(total: Int) -> Order { Order { id: 1, total: total, note: none } }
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

#[test]
fn a_record_written_from_another_has_its_other_fields_and_leaves_it_as_it_is() {
    for (body, of, gives_) in [
        (
            "let a = made(3)\n let b = Order { ..a, total: 5 }\n (a.total, b.total, b.id)",
            "(Int, Int, Int)",
            "(3, 5, 1)",
        ),
        ("let a = made(3)\n Order { ..a, note: \"x\" } == Order { id: 1, total: 3, note: \"x\" }", "Bool", "true"),
        // What it is written from is worked out once, wherever the record is.
        ("Order { ..made(2), id: 7 }.total + Order { ..made(4), id: 7 }.total", "Int", "6"),
        ("[Order { ..made(2), id: 7 }].first() is some(Order { id: 7, total: 2 })", "Bool", "true"),
        ("let pair = (made(3), 4)\n Order { ..pair.0, total: pair.1 + pair.0.total }.total", "Int", "7"),
        // One in another, and each from the last.
        (
            "Order { ..Order { ..made(2), id: 7 }, note: \"y\" } is (Order { id: 7, total: 2, note: some(\"y\") })",
            "Bool",
            "true",
        ),
        (
            "var a = made(0)\n let first = a\n for n in 0..5 { a = Order { ..a, total: a.total + n } }\n (a.total, first.total)",
            "(Int, Int)",
            "(10, 0)",
        ),
        ("map([made(1), made(2)]) { one in Order { ..one, total: one.total * 10 }.total }", "List[Int]", "[10, 20]"),
        ("fold([1, 2, 3], made(0)) { all, n in Order { ..all, total: all.total + n } }.total", "Int", "6"),
        // Of another kind taken.
        (
            "let page = Page { rows: [1, 2], next: 3, size: 4 }\n let shown = Page { ..page, rows: [\"a\"] }\n (shown.rows, shown.next.default(0), shown.size)",
            "(List[Text], Int, Int)",
            "([a], 3, 4)",
        ),
        // Of a kind that holds its own.
        (
            "let leaf = Tree { size: 1, below: [] }\n let top = Tree { ..leaf, below: [leaf, Tree { ..leaf, size: 5 }] }\n sum(top.below) { one in one.size } + top.size",
            "Int",
            "7",
        ),
    ] {
        assert_eq!(gives(&format!("pure p() -> {of} {{ {body} }}")), gives_, "{body}");
    }
}

#[test]
fn a_mistake_of_one_says_what_to_write() {
    for (body, says, help) in [
        (
            "Order { ..line, total: 3 }",
            "Order is written from another Order, and line is Line",
            "say each field of Order",
        ),
        (
            "Order { ..found, total: 3 }",
            "Order is written from another Order, and found is Option[Order]",
            "if found is some(found) { Order { ..found, ... } }",
        ),
        ("Order { ..order }", "Order { ..order } is order, with no field changed", "order"),
        (
            "Order { total: 3, ..order }",
            "what a record is written from is said once, before its fields",
            "Order { ..order, total: 3 }",
        ),
        (
            "Order { ..order, ..order, total: 3 }",
            "what a record is written from is said once, before its fields",
            "Order { ..order, total: 3 }",
        ),
        (
            "Order { ...order, total: 3 }",
            "what a record is written from follows two dots",
            "Order { ..order, total: 3 }",
        ),
        (
            "Order { ..order, id: 1, total: 3, note: none }",
            "..order gives nothing, as each field of Order is said",
            "take it out",
        ),
        ("Order { ..order, ttal: 3 }", "Order has no field ttal", "did you mean `total`?"),
        ("Order { ..order, total: \"a\" }", "total of Order is Int, found Text", ""),
        ("Order { ..ordr, total: 3 }", "unknown name ordr", "did you mean `order`?"),
        ("Order { ..made(\"a\"), id: 3 }", "total of made is Int, found Text", ""),
        ("Order { id, total: 3 }", "expected : and the value of id, found ,", "id: id"),
        ("Order { total }", "expected : and the value of total, found }", "total: total"),
    ] {
        let text = format!("pure p(order: Order, line: Line, found: Option[Order]) -> Order {{ {body} }}");
        let wrong = program(&text).err().unwrap_or_else(|| panic!("no mistake in {body}"));
        assert_eq!((wrong.reason.as_str(), wrong.all.len().max(1)), (says, 1), "{body}");
        assert!(help.is_empty() || wrong.help.as_deref() == Some(help), "{body}\n{:?}", wrong.help);
        assert!(kind_of(says).is_some(), "{says} has no page");
    }
}
