//! What an effect does through the effects it calls: the rows they touch are rows of its transaction (design limits rule
//! 1), what a condition on a person's value decides there is held to what the condition is (docs/design/personal.md),
//! and a program whose effects reach one another by many ways is checked in no more time than one of as many effects.

use skelpy_core::check::compile::compile;
use skelpy_core::syntax::parser::parse;
use std::fmt::Write;
use std::time::{Duration, Instant};

const ROWS: &str = "secret pin = env(\"PIN\")
record Row {
  id: Id
  n: Int
}
shared rows: List[Row] = []
effect add(id: Id) { allow anyone  rows[id].n <- 1 }
effect checked(code: Text, pin: secret, one: Id, other: Id) {
  allow pin.verify(code)
  rows[one].n <- 2
}
effect make() {
  allow anyone
  let id = Id.new()
  rows[id] <- Row { id: id, n: 1 }
}
effect first(a: Id, b: Id) { allow anyone  add(a) }
effect of(n: Int) locks rows {
  allow anyone
  if rows.find(|row| row.n == n) is some(row) { add(row.id) }
}
";

const NOTES: &str = "record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text
}
shared tickets: List[Ticket] = []
effect file0(id: Id, who: Id, personal note of who: Text) {
  allow caller == operator
  if tickets[id] is some(t) and t.owner == who { tickets[id].note <- note }
}
";

fn mistake(program: &str) -> Option<String> {
    parse(program, None).and_then(compile).err().map(|mistake| mistake.reason.clone())
}

fn effect(lines: &str) -> Option<String> {
    mistake(&format!("{ROWS}effect top(a: Id, b: Id, n: Int) {{\n  allow anyone\n  {lines}\n}}\n"))
}

#[test]
fn a_row_touched_through_other_effects_is_a_row_of_the_one_that_calls_them() {
    let two = Some("effect top touches rows[a] and rows[b]".to_string());
    assert_eq!(effect("rows[a].n <- 2  add(a)"), None);
    assert_eq!(effect("rows[a].n <- 2  add(b)"), two);
    // The names of the one between them are its own, and no names of this one.
    assert_eq!(effect("rows[a].n <- 2  first(a, b)"), None);
    assert_eq!(effect("rows[a].n <- 2  first(b, a)"), two);
    assert_eq!(effect("rows[b].n <- 2  first(b, a)"), None);
    // A secret is not among what a call gives.
    assert_eq!(effect("rows[a].n <- 2  checked(\"1\", a, b)"), None);
    assert_eq!(effect("rows[a].n <- 2  checked(\"1\", b, a)"), two);
}

#[test]
fn each_call_of_an_effect_that_makes_a_row_makes_another() {
    assert_eq!(effect("make()"), None);
    assert_eq!(effect("make()  make()"), Some("effect top touches rows[id] and rows[id]".into()));
    assert_eq!(effect("if n == 1 { make() } else { make() }"), None);
    assert_eq!(effect("if n == 1 { make() }  make()"), Some("effect top touches rows[id] and rows[id]".into()));
    // What is worked out in it may be another row each time it is.
    assert_eq!(effect("of(n)"), None);
    assert_eq!(effect("of(n)  of(n)"), Some("effect top touches rows[row.id] and rows[row.id]".into()));
}

#[test]
fn a_row_is_the_same_in_the_effect_it_is_given_to() {
    let told = |given: &str| {
        mistake(&format!(
            "{NOTES}effect mend(id: Id) {{
  allow caller == clock
  if tickets[id] is some(t) {{ tickets[id].note <- \"mended\" }}
}}
effect look(id: Id, other: Id) {{
  allow caller == operator
  if tickets[id] is some(t) and t.note == \"ill\" {{ after 0.ms mend({given}) }}
}}"
        ))
    };
    assert_eq!(told("id"), None, "it writes a field of the person whose note was read");
    let of_another = told("other").expect("it writes one of another person");
    assert!(of_another.contains("a personal condition cannot send mend"), "{of_another}");
}

// Effects that each call the one before by two ways, and what the first of them is.
fn ways(first: &str, params: &str, calls: impl Fn(usize) -> String) -> String {
    let mut out = first.to_string();
    for n in 1..60 {
        writeln!(out, "effect file{n}({params}) {{\n  allow caller == operator\n  {}\n}}", calls(n - 1))
            .expect("a text");
    }
    out
}

#[test]
fn effects_that_reach_one_another_by_many_ways_are_each_read_once() {
    let rows =
        ways("shared count = 0\neffect file0(n: Int) { allow caller == operator  count <- n }\n", "n: Int", |to| {
            format!("if n == {to} {{ file{to}(n) }} else {{ file{to}(n + n) }}")
        });
    // Each sends twice as many messages as the one before.
    let sends = "shared count = 0
effect log(n: Int) { allow caller == clock  count <- n }
effect file0(n: Int) { allow caller == operator  after 0.ms log(n) }
";
    let sends = ways(sends, "n: Int", |to| format!("file{to}(n)  file{to}(n + n)"));
    let person = "id: Id, who: Id, personal note of who: Text";
    let decided = ways(NOTES, person, |to| {
        format!("if note == \"{to}\" {{ file{to}(id, who, note) }} else {{ file{to}(id, who, note + note) }}")
    });
    // Two effects between each and the next, and not one twice.
    let mut apart = NOTES.to_string();
    for n in 1..40 {
        for (name, next) in [("left", "note"), ("right", "note + note")] {
            let to = n - 1;
            writeln!(apart, "effect {name}{n}({person}) {{ allow caller == operator  file{to}(id, who, {next}) }}")
                .expect("a text");
        }
        writeln!(
            apart,
            "effect file{n}({person}) {{
  allow caller == operator
  if note == \"{n}\" {{ left{n}(id, who, note) }} else {{ right{n}(id, who, note) }}
}}"
        )
        .expect("a text");
    }
    for program in [rows, sends, decided, apart] {
        let began = Instant::now();
        assert_eq!(mistake(&program), None, "{program}");
        assert!(began.elapsed() < Duration::from_secs(20), "{:?}", began.elapsed());
    }
}
