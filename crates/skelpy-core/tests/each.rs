//! What is asked of each value of a list (docs/design/library.md): what each method gives, that a chain of them goes over
//! the list once and stops as soon as what it gives is known, the kinds that a function is given and gives, and what is
//! said of each mistake.

use skelpy_core::check::compile::compile;
use skelpy_core::errors::CompileError;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoHooks, NoNames};
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::list::List;
use skelpy_core::value::{Rec, Value};

const PIECES: &str = "
enum Color { White, Black }
record Piece { id: Id, name: Text, worth: Int, color: Color }
pure heavy(piece: Piece) -> Bool { piece.worth > 4 }
";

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
        .map_or_else(|stop| format!("{stop:?}"), |value| value.show())
}

// Each mistake of a program, what it says and what it says to write.
// What a value that is given where a `Result` goes is written as.
const OK: &str = "what went well is given in an ok, ok(total), and what did not in an err, err(\"why\")";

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

// What some expressions of one kind give.
fn all_give(kind: &str, all: &[(&str, &str)]) {
    for (e, want) in all {
        assert_eq!(gives(kind, e), *want, "{e}");
    }
}

#[test]
fn some_of_a_list_is_what_it_has_there_and_nothing_where_it_has_none() {
    all_give(
        "List[Int]",
        &[
            ("[5, 3, 8].take(2)", "[5, 3]"),
            ("[5, 3, 8].take(9)", "[5, 3, 8]"),
            ("[5, 3, 8].take(0)", "[]"),
            ("[5, 3, 8].take(-1)", "[]"),
            ("[5, 3, 8].skip(2)", "[8]"),
            ("[5, 3, 8].skip(9)", "[]"),
            ("[5, 3, 8].skip(-1)", "[5, 3, 8]"),
            ("[5, 3, 8, 1].slice(1, 3)", "[3, 8]"),
            ("[5, 3, 8, 1].slice(-4, 2)", "[5, 3]"),
            ("[5, 3, 8, 1].slice(2, 99)", "[8, 1]"),
            ("[5, 3, 8, 1].slice(3, 1)", "[]"),
            ("[5, 3, 8, 1, 9].take_while(|n| n != 8)", "[5, 3]"),
            ("[5, 3, 8, 1, 9].skip_while(|n| n != 8)", "[8, 1, 9]"),
            ("[5, 3].take_while(|n| n > 0)", "[5, 3]"),
            ("[5, 3].skip_while(|n| n > 0)", "[]"),
            ("[5, 3, 8].reverse()", "[8, 3, 5]"),
            ("[5, 3, 8].with(1, 7)", "[5, 7, 8]"),
        ],
    );
    for (e, want) in [
        ("[5, 3].with(2, 7)", "a list of 2 has no item at 2 to put another in place of"),
        ("[5, 3].with(-1, 7)", "a list of 2 has no item at -1 to put another in place of"),
    ] {
        assert!(gives("List[Int]", e).contains(want), "{e}: {}", gives("List[Int]", e));
    }
}

#[test]
fn a_list_is_made_of_others_and_others_of_one() {
    all_give(
        "List[Int]",
        &[
            ("[5, 3, 8].filter_map(|n| if n > 4 { some(n * 10) } else { none })", "[50, 80]"),
            ("[some(5), none, some(8)].filter_map(|n| n)", "[5, 8]"),
            ("[1, 2].flat_map(|n| [n, n * 10])", "[1, 10, 2, 20]"),
            ("[[1, 2], [], [3]].flat_map(|of| of)", "[1, 2, 3]"),
            ("[1, 2, 3].flat_map(|n| 0..n)", "[0, 0, 1, 0, 1, 2]"),
            ("[3, 4].flat_map(|n| (0..n).filter(|k| k % 2 == 1).map(|k| k * n))", "[3, 4, 12]"),
            ("[3, 4].flat_map(|n| { if n == 3 { return [] }\n [n, n] })", "[4, 4]"),
        ],
    );
    all_give(
        "List[(Int, Text)]",
        &[
            ("[\"a\", \"b\"].enumerate()", "[(0, a), (1, b)]"),
            ("[\"a\", \"b\"].enumerate().filter(|(at, _)| at > 0)", "[(1, b)]"),
            ("[4, 5, 6].zip([\"a\", \"b\"])", "[(4, a), (5, b)]"),
            ("[4].zip([\"a\", \"b\"])", "[(4, a)]"),
            ("[4, 5].map(|n| n * 2).zip([\"a\", \"b\"].map(|c| c + c)).skip(1)", "[(10, bb)]"),
        ],
    );
    all_give(
        "List[List[Int]]",
        &[
            ("[1, 2, 3, 4, 5].chunks(2)", "[[1, 2], [3, 4], [5]]"),
            ("[1, 2].chunks(9)", "[[1, 2]]"),
            ("[1, 2, 3, 4].windows(3)", "[[1, 2, 3], [2, 3, 4]]"),
            ("[1, 2].windows(3)", "[]"),
        ],
    );
    for (e, want) in [
        ("[1].chunks(0)", "chunks are of 1 item or more, and not of 0"),
        ("[1].windows(-2)", "windows are of 1 item or more, and not of -2"),
    ] {
        assert!(gives("List[List[Int]]", e).contains(want), "{e}: {}", gives("List[List[Int]]", e));
    }
    all_give(
        "Text",
        &[
            ("[\"oak\", \"fir\"].join(\", \")", "oak, fir"),
            ("[1.5, 2].join(\"/\")", "1.5/2"),
            ("[1, 2, 3].filter(|n| n > 5).join(\", \")", ""),
        ],
    );
}

#[test]
fn values_are_put_in_order_by_themselves_or_by_what_a_function_gives() {
    all_give(
        "List[Int]",
        &[
            ("[5, 3, 8, 3].sort()", "[3, 3, 5, 8]"),
            ("[5, 3, 8].sort().reverse()", "[8, 5, 3]"),
            ("[5, 3, 8].sort_by(|n| -n)", "[8, 5, 3]"),
            ("[5, 3, 8, 3, 5].unique()", "[5, 3, 8]"),
            ("[5, 3, 8, 4].unique_by(|n| n % 2)", "[5, 8]"),
        ],
    );
    all_give(
        "List[Text]",
        &[
            ("[\"pear\", \"fig\", \"Apple\"].sort()", "[Apple, fig, pear]"),
            // Those of one key stay as they stood, and a tuple goes by its first, and then by its next.
            ("[\"pear\", \"fig\", \"plum\", \"nut\"].sort_by(|t| t.length())", "[fig, nut, pear, plum]"),
            ("[\"plum\", \"nut\", \"pear\", \"fig\"].sort_by(|t| (t.length(), t))", "[fig, nut, pear, plum]"),
            ("[\"fig\", \"plum\", \"nut\"].sort_by(|t| t.contains(\"u\"))", "[fig, plum, nut]"),
        ],
    );
    all_give(
        "(Option[Int], Option[Int])",
        &[
            ("([5, 3, 8].min(), [5, 3, 8].max())", "(some(3), some(8))"),
            ("([5, 3, 8].filter(|n| n > 9).min(), [5, 3, 8].map(|n| -n).max())", "(none, some(-3))"),
            ("([5, 3, 8].index_of(8), [5, 3, 8].index_of(7))", "(some(2), none)"),
            ("([5, 3, 8].find_index(|n| n < 5), [5, 3, 8].find_index(|n| n > 8))", "(some(1), none)"),
        ],
    );
    all_give(
        "(Bool, Bool)",
        &[
            ("([5, 3].has(3), [5, 3].has(4))", "(true, false)"),
            ("(false < true, (1, \"b\") < (1, \"a\"))", "(true, false)"),
            ("(min((2, 1), (1, 9)) == (1, 9), max(false, true))", "(true, true)"),
        ],
    );
}

#[test]
fn values_are_put_in_groups_and_apart() {
    for (kind, e, want) in [
        ("Map[Bool, List[Int]]", "[5, 3, 8].group_by(|n| n > 4)", "[false: [3], true: [5, 8]]"),
        ("Map[Text, Int]", "[\"b\", \"a\", \"b\"].group_by(|t| t).map_values(|all| all.length())", "[a: 1, b: 2]"),
        ("(List[Int], List[Int])", "[5, 3, 8].partition(|n| n > 4)", "([5, 8], [3])"),
        ("Int", "let (big, small) = [5, 3, 8].partition(|n| n > 4)\n big.sum() - small.sum()", "10"),
        (
            "Result[List[Int], Text]",
            "[4, 6].try_map(half) }\npure half(n: Int) -> Result[Int, Text] { ok(n / 2)",
            "ok([2, 3])",
        ),
        (
            "Result[List[Int], Text]",
            "[4, 5, 0].try_map(|n| if n % 2 == 0 { ok(12 / n) } else { err(\"{n} is odd\") })",
            "err(5 is odd)",
        ),
    ] {
        assert_eq!(gives(kind, e), want, "{e}");
    }
}

#[test]
fn a_chain_with_a_place_or_an_end_in_it_goes_no_further_than_it() {
    all_give(
        "List[Int]",
        &[
            // What comes after the last taken is not worked out.
            ("[2, 5, 0].map(|n| 10 / n).take(2)", "[5, 2]"),
            ("[2, 5, 0].take(2).map(|n| 10 / n)", "[5, 2]"),
            ("[0, 2, 5].skip(1).map(|n| 10 / n)", "[5, 2]"),
            ("[2, 5, 0].map(|n| 10 / n).take_while(|n| n > 4)", "[5]"),
            ("[1, 2, 3, 4, 5, 6].filter(|n| n % 2 == 0).skip(1).take(1)", "[4]"),
            ("[1, 2, 3, 4].skip(1).skip(1).take(5).skip(1)", "[4]"),
            ("[1, 2, 3].flat_map(|n| [n, n]).take(3)", "[1, 1, 2]"),
            ("[1, 2, 3].flat_map(|n| [n, n, n].take(2)).skip(1).take(4)", "[1, 2, 2, 3]"),
            ("(0..1000000000).take(3)", "[0, 1, 2]"),
            ("(0..1000000000).map(|n| n * n).skip(2).take(2)", "[4, 9]"),
        ],
    );
    all_give(
        "Int",
        &[
            ("[7, 8, 9].enumerate().sum(|(at, n)| at * n)", "26"),
            ("[7, 8, 9].zip([1, 2, 3]).fold(0, |all, (a, b)| all + a * b)", "50"),
            ("[7, 8, 9].enumerate().filter(|(at, _)| at != 1).map(|(_, n)| n).sum()", "16"),
            ("[7, 8].enumerate().enumerate().sum(|(i, (j, n))| i + j + n)", "17"),
            (
                "var out = 0\n for (at, n) in [7, 8, 9].enumerate().skip(1) { out = out * 100 + at * 10 + n }\n out",
                "1829",
            ),
            (
                "var out = 0\n for n in [1, 2, 3].flat_map(|n| [n, n * 10]) { if n == 2 { continue }\n \
                 if n == 3 { break }\n out = out + n }\n out",
                "31",
            ),
            ("[1, 2, 3].flat_map(|n| [n, n * 10]).take(3).last().default(0)", "2"),
            ("[1, 2, 3].flat_map(|n| [n, n * 10]).find(|n| n > 5).default(0)", "10"),
            ("[1, 2, 3].flat_map(|n| [n, n * 10]).index_of(20).default(0)", "3"),
            ("[1, 2, 3].take(2).length()", "2"),
        ],
    );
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

const STONES: &str = "
enum Color { White, Black }
record Stone { id: Int, shelf: Int, color: Color, name: Text, weight: Int }
pure half(n: Int) -> Option[Int] { if n % 2 == 0 { some(n / 2) } else { none } }
";

// A stone on a shelf: one in three is white, and six names and seven weights go round.
fn stone(n: i64, shelf: i64) -> Value {
    let color = Value::Tag(if n % 3 == 0 { "White" } else { "Black" }.into());
    Value::Rec(Rec::sorted(vec![
        ("id".into(), Value::Int(n)),
        ("shelf".into(), Value::Int(shelf)),
        ("color".into(), color),
        ("name".into(), Value::text(format!("stone {}", n % 6))),
        ("weight".into(), Value::Int(n % 7)),
    ]))
}

// So many stones, on ten shelves.
fn stones(many: i64) -> List {
    (0..many).map(|n| stone(n, n % 10)).collect()
}

struct Steps(u64);

impl Hooks for Steps {
    fn steps(&self) -> u64 {
        self.0
    }

    fn spent(&mut self, steps: u64) {
        self.0 -= steps;
    }
}

// What a pure gives of stones and a shelf, and the steps it takes.
fn of_stones(code: &Code, pure: &str, stones: &List, shelf: i64) -> (String, u64) {
    const MOST: u64 = 100_000_000;
    let (func, mut hooks) = (code.pure(pure).expect("the pure"), Steps(MOST));
    let given = [Value::List(stones.clone()), Value::Int(shelf)];
    let gave = Machine::new().run(code, func, given, &mut hooks, &NoNames);
    (gave.map_or_else(|stop| format!("{stop:?}"), |value| value.show()), MOST - hooks.0)
}

// The rows a chain keeps for what a field of theirs holds are those the list has under it, and the chain gives what it
// gives when every row is tested: `<<a == b>>` is written `a == b`, which is read through the index of the field from the
// second time on, and `(a == b) == true`, which is no field equal to a value and tests each row.
#[test]
fn a_chain_that_keeps_the_rows_a_field_says_gives_what_testing_every_row_does() {
    let chains = [
        ("Int", "stones.count(|s| <<s.shelf == shelf>> and s.weight > 2)"),
        ("Int", "stones.count(|s| s.weight > 2 and <<shelf == s.shelf>>)"),
        ("List[Int]", "stones.filter(|s| <<s.shelf == shelf>>).map(|s| s.id)"),
        ("Bool", "stones.any(|s| <<s.color == White>> and <<s.shelf == shelf>> and s.weight == 6)"),
        ("Option[Stone]", "stones.find(|s| <<s.shelf == shelf>> and s.weight == 6)"),
        ("Option[Stone]", "stones.filter(|s| <<s.shelf == shelf>>).min_by(|s| s.weight)"),
        ("Option[Int]", "stones.filter(|s| <<s.shelf == shelf>>).find_index(|s| s.weight == 6)"),
        ("Int", "stones.filter(|s| <<s.shelf == shelf>>).filter(|s| <<s.color == Black>>).sum(|s| s.weight)"),
        ("Int", "var all = 0\n for s in stones.filter(|s| <<s.shelf == shelf>>) { all = all + s.weight }\n all"),
        ("List[(Int, Int)]", "stones.filter(|s| <<s.shelf == shelf>>).enumerate().map(|(at, s)| (at, s.id)).take(4)"),
        (
            "(Option[Stone], Int)",
            "(stones.filter(|s| <<s.shelf == shelf>>).last(), stones.filter(|s| <<s.shelf == shelf>>).length())",
        ),
        ("Int", "stones.count(|s| <<s.name == \"stone 4\">>)"),
        ("Bool", "stones.filter(|s| <<s.shelf == shelf>>).all(|s| <<s.color == White>>)"),
        (
            "List[Int]",
            "stones.filter(|s| s.weight < 3).flat_map(|light| stones.filter(|s| <<s.id == light.id>>)).map(|s| s.id).take(5)",
        ),
        // What is no row of the list, or not every row that comes to the end, is not looked for by a field.
        ("Bool", "stones.all(|s| <<s.shelf == shelf>>)"),
        ("Option[Int]", "stones.find_index(|s| <<s.shelf == shelf>>)"),
        ("Int", "stones.skip(15).count(|s| <<s.shelf == shelf>>)"),
        ("Int", "stones.take(45).count(|s| <<s.shelf == shelf>>)"),
        ("Int", "stones.map(|s| s.shelf).count(|n| <<n == shelf>>)"),
        ("Int", "stones.count(|s| <<s.shelf == s.weight>>)"),
        ("Int", "stones.count(|s| <<s.shelf == shelf>> or s.weight == 0)"),
        // A name the function gives itself, of each row, is not known before the first: reading it there stopped the
        // call, as a name that is not there.
        ("Int", "stones.count(|s| half(s.weight) is some(h) and <<s.shelf == h>>)"),
        ("Int", "stones.filter(|s| half(s.weight) is some(h) and <<h == s.shelf>>).length()"),
    ];
    let pures = |found: bool| {
        let (open, close) = if found { ("", "") } else { ("(", ") == true") };
        let pure = |(at, (kind, e)): (usize, &(&str, &str))| {
            let e = e.replace("<<", open).replace(">>", close);
            format!("pure p{at}(stones: List[Stone], shelf: Int) -> {kind} {{ {e} }}\n")
        };
        let text = format!("{STONES}{}", chains.iter().enumerate().map(pure).collect::<String>());
        Code::new(&parse(&text, None).and_then(compile).unwrap_or_else(|why| panic!("{why}\n{text}")))
    };
    let (found, tested) = (pures(true), pures(false));
    for (at, (_, e)) in chains.iter().enumerate() {
        let pure = format!("p{at}");
        // The first time the list is asked by a field, the second, when its index is made, and with the index there.
        let mut all = stones(200);
        for turn in 0..5 {
            for shelf in [3, 7, 12] {
                let want = of_stones(&tested, &pure, &stones(0).concat(&all), shelf).0;
                assert_eq!(of_stones(&found, &pure, &all, shelf).0, want, "{e}, shelf {shelf}, turn {turn}");
            }
            // A stone moved to another shelf, one more, and one taken away: the index goes on with each.
            let moved = all.slot_at(turn * 31 + 3).expect("a slot");
            all = all.set(moved, stone(900 + i64::try_from(turn).expect("few"), 7)).push(stone(990, 3));
            all = all.remove(all.slot_at(13).expect("a slot"));
        }
    }
    // What the chains give is what a count by hand does.
    assert_eq!(of_stones(&found, "p0", &stones(200), 3).0, "12");
    assert_eq!(of_stones(&tested, "p0", &stones(200), 3).0, "12");
}

// The rows of a long list that hold a value in a field are found, and the others not gone over, from the second time the
// list is asked by the field: by an index the list keeps and each change brings on. A list a program makes on its way is
// gone over as it is, and so is a short one.
#[test]
fn the_rows_a_field_says_are_found_without_going_over_the_others() {
    let text = format!(
        "{STONES}pure found(stones: List[Stone], shelf: Int) -> Int {{ stones.count(|s| s.shelf == shelf and s.weight > 2) }}
pure tested(stones: List[Stone], shelf: Int) -> Int {{ stones.count(|s| (s.shelf == shelf) == true and s.weight > 2) }}
pure fewest(stones: List[Stone], shelf: Int) -> Int {{ stones.count(|s| s.color == Black and s.id == shelf) }}
pure made(stones: List[Stone], shelf: Int) -> Int {{
  let light = stones.filter(|s| s.weight < 9)
  light.count(|s| s.shelf == shelf and s.weight > 2)
}}"
    );
    let code = Code::new(&parse(&text, None).and_then(compile).unwrap_or_else(|why| panic!("{why}")));
    let all = stones(4000);
    let every = of_stones(&code, "tested", &all, 3);
    assert_eq!(every.0, "229");
    // Every row the first time, and a tenth of them after.
    let first = of_stones(&code, "found", &all, 3);
    assert_eq!(first.0, every.0);
    assert!(first.1 * 10 > every.1 * 9, "{first:?} {every:?}");
    for _ in 0..2 {
        let then = of_stones(&code, "found", &all, 3);
        assert_eq!(then.0, every.0);
        assert!(then.1 * 6 < every.1, "{then:?} {every:?}");
    }
    // The list a change makes is found in as the one before it.
    let moved = all.set(all.slot_at(3).expect("a slot"), stone(3, 4)).push(stone(4003, 3));
    let (after, want) = (of_stones(&code, "found", &moved, 3), of_stones(&code, "tested", &moved, 3));
    assert_eq!(after.0, want.0);
    assert!(after.1 * 6 < want.1, "{after:?} {want:?}");
    // Of two fields, the rows are those of the one that has the fewest: one stone, and not the two in three that are black.
    let asked: Vec<(String, u64)> = (0..3).map(|_| of_stones(&code, "fewest", &all, 3)).collect();
    assert_eq!((asked[0].0.as_str(), asked[2].0.as_str()), ("0", "0"));
    assert!(asked[2].1 * 100 < asked[0].1, "{asked:?}");
    // A list made on the way is another each time, and no index is made of it to be read once.
    let on_the_way: Vec<u64> = (0..3).map(|_| of_stones(&code, "made", &all, 3).1).collect();
    assert!(on_the_way.iter().all(|steps| *steps == on_the_way[0]), "{on_the_way:?}");
    // A short list is gone over.
    let few = stones(30);
    let short: Vec<u64> = (0..3).map(|_| of_stones(&code, "found", &few, 3).1).collect();
    assert!(short.iter().all(|steps| *steps == short[0]), "{short:?}");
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
fn two_lists_are_gone_over_together_and_both_left_with_the_loop() {
    all_give(
        "List[Int]",
        &[
            ("(0..5).zip([7, 8]).map(|(at, n)| at + n)", "[7, 9]"),
            ("[1, 2, 3].zip(0..9).zip([4, 5]).map(|((a, b), c)| a * 100 + b * 10 + c)", "[104, 215]"),
            // Of those left out, none is set beside one of the other list.
            ("[1, 2, 3, 4].filter(|n| n % 2 == 0).zip([7, 8, 9]).map(|(a, b)| a * b)", "[14, 32]"),
            ("[1, 2, 3].skip(1).zip([7, 8]).skip(1).map(|(a, b)| a * b)", "[24]"),
            ("[1, 2].flat_map(|n| [n, n].zip([5, 6]).map(|(a, b)| a * b))", "[5, 6, 10, 12]"),
            ("[1, 2].zip([[3, 4], [5, 6]]).flat_map(|(a, of)| of.zip(of.skip(1)).map(|(b, c)| a * b * c))", "[12, 60]"),
        ],
    );
    all_give(
        "Int",
        &[
            ("[4, 5, 6].zip([1, 2, 3]).find(|(_, b)| b == 2).default((0, 0)).0", "5"),
            (
                "var out = 0\n for (a, b) in [1, 2, 3].zip([10, 20, 30]) { if a == 3 { break }\n out = out + a * b }\n out",
                "50",
            ),
            (
                "var out = 0\n for n in [1, 2] { for (a, b) in [1, 2, 3].zip([10, 20]) { if b > n * 10 { break }\n \
                 out = out + a * n } }\n out",
                "7",
            ),
            ("for n in [1, 2] { for (a, b) in [1, 2, 3].zip([10, 20]) { if a == n * 2 { return b } } }\n 0", "20"),
        ],
    );
    // What ends the pure before the walk of the first list was begun leaves the other.
    let early = "some([1, 2].zip([1, 2]).zip(other()?).length()) }\npure other() -> Option[List[Int]] { none";
    assert_eq!(gives("Option[Int]", early), "none");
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
            "[true].min_by(|b| some(b))",
            "Key of min_by is a kind that has Ordered, and Option[Bool] has none",
            "what is put in order is a number, an amount, a time of any kind, a Text, a Bool, or a tuple of these",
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

#[test]
fn a_mistake_of_a_method_of_a_list_says_which_to_write() {
    for (kind, e, why, help) in [
        (
            "List[Int]",
            "[1].sort(|n| -n)",
            "sort puts values in their own order, and sort_by in that of what its function gives",
            "[1].sort_by(|n| -n)",
        ),
        (
            "List[Int]",
            "[1].sort_by()",
            "sort_by goes by what its function gives, and sort by the values themselves",
            "[1].sort()",
        ),
        (
            "Option[Int]",
            "[1].min(|n| -n)",
            "min gives the least value, and min_by the one its function gives the least of",
            "[1].min_by(|n| -n)",
        ),
        (
            "Option[Int]",
            "[1].max_by()",
            "max_by goes by what its function gives, and max by the values themselves",
            "[1].max()",
        ),
        (
            "List[Int]",
            "[1].unique(|n| n % 2)",
            "unique keeps one of each value, and unique_by one of those its function gives the same of",
            "[1].unique_by(|n| n % 2)",
        ),
        ("Int", "min([1, 2])", "min takes two values, found 1", "[1, 2].min()"),
        ("Bool", "[1].contains(1)", "contains is asked of a Text, found List[Int]", "[1].has(1)"),
        ("List[Int]", "[1].take([2])", "take takes Int, found List[Int]", ""),
        (
            "List[Int]",
            "[1].sort_by(|a, b| a - b)",
            "sort_by goes by what its function gives of one value, and this one is given two",
            "[1].sort_by(|a| a), or what of a it goes by",
        ),
        ("List[Int]", "[1].flat_map(|n| n)", "the function returns List, found Int", ""),
        ("Result[List[Int], Text]", "[1].try_map(|n| n)", "the function returns a Result, found Int", OK),
        (
            "List[Option[Int]]",
            "[none, some(1)].sort()",
            "T of sort is a kind that has Ordered, and Option[Int] has none",
            "[none, some(1)].sort_by(|x| ...) goes by what its function gives of each; what is put in order is a number, an amount, a time of any kind, a Text, a Bool, or a tuple of these",
        ),
        (
            "Text",
            "[[1], [2]].join(\", \")",
            "T of join is a kind that has Shown, and List[Int] has none",
            "a text shows a number, a Text, a Bool, an Id, a time of any kind, an amount, Bytes, and a tag that holds nothing",
        ),
        ("List[Int]", "[1].reverze()", "List[Int] has no method reverze", "did you mean `reverse`?"),
        ("Bool", "some(1) < some(2)", "Option[Int] may be missing: test it with `is some` first", ""),
    ] {
        let found = mistakes(&format!("pure p() -> {kind} {{ {e} }}"));
        assert_eq!(found, [(why.to_string(), help.to_string())], "{e}");
    }
    // What another language names so is said with what is written here.
    let found = mistakes("pure p() -> List[Int] { [[1]].flatten() }");
    assert_eq!(found[0].1, "xs.flat_map(|x| x) is one list of those it holds");
    // A field that has an order is what the rows of a record may go by.
    let kinds = "enum Place { At(Int, Int)  Nowhere }\nrecord Star { place: Place  light: Float  name: Text }\n";
    let found = mistakes(&format!("{kinds}pure p(all: List[Star]) -> List[Star] {{ all.sort() }}"));
    assert!(found[0].1.starts_with("all.sort_by(|x| x.light) goes by what its function gives of each; "), "{found:?}");
}
