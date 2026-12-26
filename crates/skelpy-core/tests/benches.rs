//! What a bench holds, `bench "..." for each (cards in [5, 52]) { ... measure { ... } ... }`: a bench is written as a
//! test is, around the one block of its lines whose time is taken, and each mistake in it is said for what it is.

use skelpy_core::check::compile::compile;
use skelpy_core::syntax::parser::parse;

const HEAPS: &str = r#"
secret pin = env("PIN")
secret poet = model("https://poet.example.com", "small", env("POET_KEY")) keeps nothing

shared heaps: Map[Int, Int] = [3: 5]
shared taken = 0

pure sorted(cards: List[Int]) -> List[Int] {
  cards.sort()
}

effect take(heap: Int, stones: Int) -> Int locks taken {
  allow anyone
  let some(left) = heaps[heap] else { reject "there is no such heap" }
  if left < stones { reject "it has fewer stones" }
  heaps[heap] <- left - stones
  taken <- taken + stones
  taken
}
"#;

// The reasons of the mistakes of a program, each with its help.
fn mistakes(text: &str) -> Vec<(String, String)> {
    match parse(&format!("{HEAPS}{text}"), None).and_then(compile) {
        Ok(_) => Vec::new(),
        Err(mistake) => {
            let all = if mistake.all.is_empty() { vec![mistake] } else { mistake.all };
            all.into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
        }
    }
}

#[test]
fn a_bench_measures_what_the_program_does() {
    for lines in [
        // A value alone is worked out and let go, on the last line.
        "measure { sorted([3, 1, 2]) }",
        "let cards = [3, 1, 2]\n measure { sorted(cards) }",
        "measure {\n let cards = sorted([3, 1, 2])\n cards.length() + 1\n }",
        "measure { if taken == 0 { sorted([3, 1, 2]) } else { min(taken, 3) } }",
        // What it starts from is before it, and what is so once it has run is after it.
        "heaps = [3: 50]\n pin = \"1234\"\n measure { take(3, 2) as anna }\n expect heaps[3] == some(48)",
        "take(3, 1) as anna\n measure { let all = take(3, 2) as bruno }\n expect taken == 3",
        "measure {\n at 1.min { take(3, 1) as anna }\n at once { take(3, 1) as anna  take(3, 1) as bruno }\n }",
        "measure { if taken == 0 { take(3, 1) as anna } }",
        "poet.ask(_) -> \"a poem\"\n session tab\n measure { sorted([]) }",
    ] {
        for header in ["", "for each (n in [1, 4])", "for each (n in 1..3, m in [n, 4]) where m > n"] {
            assert_eq!(mistakes(&format!("bench \"it\" {header} {{\n {lines}\n}}")), [], "{lines}");
        }
    }
    // The words are names as any other, and a bench may have the name of a test.
    let named = "pure measure(bench: Int) -> Int { bench + 1 }
test \"one\" { expect measure(1) == 2 }
bench \"one\" { measure { measure(1) } }";
    assert_eq!(mistakes(named), []);
}

#[test]
fn each_mistake_in_a_bench_is_said_for_what_it_is() {
    let around = "measure { ... } around the lines whose time is taken";
    let holds = "a measure holds what the program does, and no other line of a bench";
    let (before, after) = ("say it on a line before the block", "say it after the block");
    for (lines, reason, help) in [
        ("take(3, 1) as anna", "a bench measures a block of its lines, and this one measures none", around),
        (
            "measure { sorted([1]) }\n measure { sorted([2]) }",
            "a bench measures one block, and this is the second",
            "write another bench for it",
        ),
        (
            "if taken == 0 { measure { sorted([1]) } }",
            "a measure is a line of its bench, and in no other block",
            around,
        ),
        ("measure { measure { sorted([1]) } }", "a measure is a line of its bench, and in no other block", around),
        ("measure { }", "a measure holds the lines whose time is taken", "measure { sorted(cards) }"),
        ("measure { take(3, 1) as anna\n expect taken == 1 }", holds, after),
        ("measure { take(3, 9) as anna\n expect reject \"it has fewer stones\" }", holds, after),
        ("measure { take(3, 9) as anna\n expect failure busy }", holds, after),
        ("measure { taken = 4\n take(3, 1) as anna }", holds, before),
        ("measure { pin = \"1234\"\n take(3, 1) as anna }", holds, before),
        ("measure { session tab\n take(3, 1) as anna }", holds, before),
        ("measure { poet.ask(_) -> \"a poem\"\n take(3, 1) as anna }", holds, before),
        (
            "measure { [1].length()\n take(3, 1) as anna }",
            "a value on a line of its own does nothing in a bench",
            "check it, expect ..., or measure what works it out, as the last line of the measure",
        ),
        (
            "[1].length()\n measure { take(3, 1) as anna }",
            "a value on a line of its own does nothing in a bench",
            "check it, expect ..., or measure what works it out, as the last line of the measure",
        ),
        ("measure { allow anyone }", "allow cannot be in a bench", ""),
        (
            "measure { heaps[3] <- 4 }",
            "a bench does not write heaps: an effect does",
            "say what the bench starts from on its first lines, heaps = value, or call an effect that writes it",
        ),
    ] {
        let found = mistakes(&format!("bench \"it\" {{\n {lines}\n}}"));
        assert_eq!(found[0].0, reason, "{lines}: {found:?}");
        if !help.is_empty() {
            assert_eq!(found[0].1, help, "{lines}");
        }
        assert_eq!(found.len(), 1, "{lines}: {found:?}");
    }
    for (text, reason, help) in [
        (
            "test \"it\" { measure { sorted([1]) } }",
            "measure cannot be in a test",
            "a bench takes the time of a block: bench \"...\" { measure { ... } }",
        ),
        (
            "bench \"it\" for all (n in [1]) { measure { sorted([n]) } }",
            "a bench is measured with each of the values it names",
            "for each (seats in [1, 20]) { ... }",
        ),
        (
            "bench \"it\" (n in [1]) { measure { sorted([n]) } }",
            "a bench of more values than one says for each, and names them",
            "for each (seats in [1, 20]) { ... }",
        ),
        (
            "bench \"it\" for each (n in [taken]) { measure { sorted([n]) } }",
            "taken is read here, and what a bench is tried with is chosen before it starts",
            "choose it from values and pures alone, and read taken on a line of the bench",
        ),
    ] {
        assert_eq!(mistakes(text), [(reason.to_string(), help.to_string())], "{text}");
    }
    let twice = "bench \"it\" { measure { sorted([1]) } }\nbench \"it\" { measure { sorted([2]) } }";
    let found = mistakes(twice);
    assert!(found[0].0.starts_with("a bench named \"it\" is already on line "), "{found:?}");
}
