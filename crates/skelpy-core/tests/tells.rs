//! What a test says of what is outside its program: a message of a gate is one call, of an effect that the gate names;
//! a queue is that of shared state; and `history.of(bank.post("/charges", _))` asks how many times a system was asked.

use skelpy_core::check::compile::compile;
use skelpy_core::syntax::parser::parse;

const BELL: &str = r#"
secret bank = http("https://bank.example.com", env("BANK_KEY")) keeps nothing
secret poet = model("https://poet.example.com", "small", env("POET_KEY")) keeps nothing
secret shelf = sqlite("shelf.db")
secret clapper = env("CLAPPER")

shared rings = 0
shared ticks: List[Int] = []

gate ring secret clapper key event: Text {
  rung(times: Int)
  tick(at: Int)
}

effect rung(times: Int) locks rings {
  allow caller == ring
  rings <- rings + times
}

effect tick(at: Int) locks ticks {
  allow caller == ring
  ticks <- ticks + [at]
}

effect other() {
  allow anyone
}
"#;

// The mistakes of the program with a text after it, each with its help.
fn mistakes(text: &str) -> Vec<(String, String)> {
    match parse(&format!("{BELL}{text}"), None).and_then(compile) {
        Ok(_) => Vec::new(),
        Err(mistake) => {
            let all = if mistake.all.is_empty() { vec![mistake] } else { mistake.all };
            all.into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
        }
    }
}

fn one(text: &str) -> (String, String) {
    let mut all = mistakes(text);
    assert_eq!(all.len(), 1, "{all:?}\n{text}");
    all.remove(0)
}

fn told(reason: &str, help: &str) -> (String, String) {
    (reason.to_string(), help.to_string())
}

#[test]
fn a_message_of_a_gate_is_one_call_of_an_effect_it_names() {
    let good = "test \"it rings\" {
  gate ring key \"a\" { rung(3) }
  gate ring key \"b\" { tick(4) }
  expect rings == 3
}";
    assert_eq!(mistakes(good), []);
    let said = |line: &str| one(&format!("test \"it rings\" {{\n  {line}\n}}"));
    assert_eq!(
        said("gate rang key \"a\" { rung(3) }"),
        told("rang is not a gate of this program", "did you mean `ring`?")
    );
    assert_eq!(
        said("gate ring key \"a\" { }"),
        told("a message of ring makes one call, and this one makes none", "gate ring key \"a\" { rung(...) }")
    );
    assert_eq!(
        said("gate ring key \"a\" { rung(3) tick(4) }"),
        told(
            "a message of ring makes one call, and this one makes 2",
            "a block for each call, with a key of its own: gate ring key \"...\" { rung(...) }"
        )
    );
    assert_eq!(
        said("gate ring key \"a\" { other() }"),
        told("a message of ring does not call other", "gate ring takes rung(...), tick(...), and nothing else")
    );
    assert_eq!(
        said("gate ring key \"a\" { rung(3) as anna }"),
        told("a message of ring calls as ring, and not as anna", "rung(...), whose caller is ring")
    );
}

#[test]
fn a_full_queue_is_that_of_shared_state() {
    let said = |name: &str| format!("test \"busy\" {{\n  queue {name} full {{\n    other() as anna\n  }}\n}}");
    assert_eq!(mistakes(&said("ticks")), []);
    assert_eq!(one(&said("tick")), told("tick is not shared state, and has no queue", "did you mean `ticks`?"));
}

#[test]
fn the_history_of_a_test_is_asked_what_was_asked_of_a_system() {
    let said = |asked: &str| format!("test \"asked\" {{\n  expect history.of({asked}) == 1\n}}");
    for good in [
        "bank.get(\"/rate\")",
        "bank.get(_)",
        "bank.post(\"/charges\", _)",
        "bank.post(_, (\"Go\", 40))",
        "bank.post(\"/charges\", _,)",
        "poet.ask(_)",
        "poet.ask(\"a verse\")",
        "rung",
    ] {
        assert_eq!(mistakes(&said(good)), [], "{good}");
    }
    let bank = "history.of(bank.get(\"/path\")), or history.of(bank.post(\"/path\", _))";
    for (asked, reason, help) in [
        ("bank.post(\"/charges\")", "bank is not asked post(\"/charges\")", bank),
        ("bank.get(\"/rate\", _)", "bank is not asked get(\"/rate\", _)", bank),
        ("bank.ask(_)", "bank is not asked ask(_)", bank),
        ("poet.get(_)", "poet is not asked get(_)", "history.of(poet.ask(_))"),
        ("bnk.get(_)", "bnk is not a model or a service of this program", "did you mean `bank`?"),
        (
            "shelf.query(_)",
            "shelf is not a model or a service of this program",
            "a test gives it its tables: database shelf \"create table ...\"",
        ),
        ("bank.get(3)", "expected Text, found Int", "a text shows a value in a hole: \"{x}\""),
        ("bank.post(\"/pins\", clapper)", "a secret is never sent", ""),
        ("rung(3)", "history.of takes an effect, and is how many times it was called", "history.of(rung)"),
        (
            "\"rung\"",
            "history.of takes an effect, and is how many times it was called",
            "history.of(name), of an effect",
        ),
        ("", "history.of takes an effect, and is how many times it was called", "history.of(name), of an effect"),
        ("rug", "unknown name rug", "did you mean `rung`?"),
    ] {
        assert_eq!(one(&said(asked)), told(reason, help), "{asked}");
    }
}

#[test]
fn what_was_asked_is_read_in_a_test_alone() {
    let read = "history is read in a test, which asks what the program did";
    for text in [
        "invariant history.of(bank.post(\"/charges\", _)) < 3",
        "pure asked() -> Int { history.of(bank.get(\"/rate\")) }",
        "effect count() locks rings {\n  allow anyone\n  rings <- history.of(poet.ask(_))\n}",
    ] {
        assert_eq!(one(text), told(read, ""), "{text}");
    }
}

#[test]
fn at_once_holds_the_calls_of_windows_and_of_gates() {
    let said = |calls: &str| format!("test \"at once\" {{\n  at once {{ {calls} }}\n  expect rings < 9\n}}");
    for good in [
        "other() as anna other() as anna",
        "other() as anna other() as bruno gate ring key \"a\" { rung(3) } gate ring key \"a\" { rung(3) }",
    ] {
        assert_eq!(mistakes(&said(good)), [], "{good}");
    }
    let calls = "at once { buy(go) as anna  buy(go) as bruno }, and what is so once each has ended after it";
    for (wrong, reason, help) in [
        ("other() as anna", "at once is of two calls or more", {
            "write the call on a line of its own, or another beside it: buy(go) as anna  buy(go) as bruno"
        }),
        ("", "at once is of two calls or more", {
            "write the call on a line of its own, or another beside it: buy(go) as anna  buy(go) as bruno"
        }),
        ("other() as anna expect rings == 0", "at once holds calls, and nothing else", calls),
        ("other() as anna let now_so = rings", "at once holds calls, and nothing else", calls),
        ("other() as anna at 5.s { other() as anna }", "at once holds calls, and nothing else", calls),
        ("other() as anna at once { other() as anna other() as anna }", "at once holds calls, and nothing else", calls),
        ("other() as anna other()", "a call made at once says whose window makes it", "other(...) as anna"),
        (
            "let one = look() as anna put(one) as bruno",
            "one is what a call made at once gives, and is known once each has ended",
            "read it after the block, or make that call on a line before it",
        ),
    ] {
        let given = "effect look() -> Int { allow anyone  rings }\neffect put(n: Int) { allow anyone }\n";
        assert_eq!(one(&format!("{given}{}", said(wrong))), told(reason, help), "{wrong}");
    }
    // What each gives is named for the lines after the block.
    let given = "effect look() -> Int { allow anyone  rings }\ntest \"after\" {
  at once { let one = look() as anna let two = look() as bruno }
  expect one == two
}";
    assert_eq!(mistakes(given), []);
}

#[test]
fn a_line_of_a_test_is_not_one_of_an_effect() {
    for (line, reason, help) in [
        (
            "expect rings == 0",
            "expect cannot be in an effect",
            "a test says what is so; an effect refuses what is not, `if not so { reject \"why\" }`",
        ),
        (
            "at 5.s { other() }",
            "another time cannot be in an effect",
            "a test goes on at another time; an effect sends a message that comes then, `after 5.min remind(id)`",
        ),
        (
            "at once { other() as anna other() as anna }",
            "at once cannot be in an effect",
            "a test makes calls at the same moment; an effect calls one after another, in one commit",
        ),
        (
            "gate ring key \"a\" { rung(3) }",
            "a message of a gate cannot be in an effect",
            "a test says what another system sends to a gate",
        ),
        ("queue ticks full { other() }", "a full queue cannot be in an effect", "a test says that a queue is full"),
    ] {
        let text = format!("effect all() locks rings {{\n  allow anyone\n  {line}\n  rings <- 1\n}}");
        assert_eq!(one(&text), told(reason, help), "{line}");
    }
}
