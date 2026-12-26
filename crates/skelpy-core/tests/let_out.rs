//! What a program lets out, however it is written: what another system is sent of a person's and what for, a total that
//! `declassify` publishes (docs/design/personal.md), and a copy that may be old, which is not taken for what it copies.

use skelpy_core::check::compile::compile;
use skelpy_core::package::read::resolve_program;
use skelpy_core::package::{Failure, MapTree};
use skelpy_core::syntax::parser::parse;

// The first mistake of a program, or none.
fn mistake(program: &str) -> Option<String> {
    parse(program, None).and_then(compile).err().map(|mistake| mistake.reason.clone())
}

fn passes(program: &str) {
    assert_eq!(mistake(program), None, "{program}");
}

fn refused(program: &str, why: &str) {
    let found = mistake(program).unwrap_or_else(|| panic!("let through:\n{program}"));
    assert!(found.contains(why), "{found}\n{program}");
}

// An effect that works out a value with a model, for two purposes.
fn asks(value: &str) -> String {
    format!(
        "purpose support \"Answering\"
purpose ads \"Selling\"
secret helper = model(\"memory://helper\") keeps nothing
record Person {{
  id: Id
  personal note of id: Text for support
  personal likes of id: Text for ads
  days: Int
}}
shared people: List[Person] = []
effect visit(helper: secret, id: Id) for support, ads {{
  allow caller == operator
  if people[id] is some(p) {{
    let said = {value}
  }}
}}
effect like(helper: secret, id: Id) for ads {{
  allow caller == operator
  if people[id] is some(p) {{ let said = helper.ask(p.likes) for ads }}
}}"
    )
}

#[test]
fn a_model_asked_by_a_line_of_a_value_is_told_what_decided_it() {
    let decided = ", which tells helper a person's data, and says no purpose";
    for lines in [
        "if p.note == \"ill\" { z = helper.ask(\"hi\") }",
        "if p.days > 3 { z = \"\" } else if p.note == \"ill\" { z = helper.ask(\"hi\") }",
        "for i in 0..p.note.length() { z = helper.ask(\"hi\") }",
        "while z == \"\" and p.note != \"\" { z = helper.ask(\"hi\") }",
        "for i in 0..3 {
        if p.note == \"ill\" { break }
        z = helper.ask(\"hi\")
      }",
        "for i in 0..3 {
        z = helper.ask(\"hi\")
        let x = if p.note == \"ill\" { break } else { 1 }
      }",
        "z = match p.note { \"ill\" -> helper.ask(\"hi\"), _ -> \"\" }",
        "z = [p.note].find(|note| note == \"ill\").default(helper.ask(\"hi\"))",
        "var ill = false
      if p.note == \"ill\" { ill = true }
      if ill { z = helper.ask(\"hi\") }",
    ] {
        let program = asks(&format!("if p.days > 0 {{ var z = \"\"  {lines}  z }} else {{ \"\" }}"));
        refused(&program, decided);
        // Said, it is what the note is kept for; and decided by what is no person's, it says nothing.
        passes(&program.replace("helper.ask(\"hi\")", "helper.ask(\"hi\") for support"));
        refused(
            &program.replace("helper.ask(\"hi\")", "helper.ask(\"hi\") for ads"),
            "helper.ask(...) sends Person.note, which is kept for support, for ads",
        );
        passes(
            &program
                .replace("[p.note].find(|note| note == \"ill\").default(helper.ask(\"hi\"))", "helper.ask(\"hi\")")
                .replace("match p.note { \"ill\" ->", "match p.days { 3 ->")
                .replace("p.note.length()", "p.days")
                .replace("p.note == \"ill\"", "p.days == 3")
                .replace("p.note != \"\"", "p.days != 3"),
        );
    }
}

#[test]
fn a_model_asked_after_an_effect_may_have_ended_is_told_what_decided_it() {
    let effect = |allow: &str, lines: &str| {
        format!(
            "purpose support \"Answering\"
secret helper = model(\"memory://helper\") keeps nothing
record Person {{
  id: Id
  personal note of id: Text for support
  days: Int
}}
shared people: List[Person] = []
effect visit(helper: secret, id: Id) -> Option[Int] for support locks people {{
  allow {allow}
  {lines}
  some(1)
}}"
        )
    };
    let ask = "let said = helper.ask(\"hi\")";
    for (allow, lines) in [
        ("anyone", format!("if people[caller] is some(me) {{ if me.note == \"ill\" {{ reject \"no\" }} }}\n  {ask}")),
        ("anyone", format!("if people[caller] is some(me) {{ if me.note == \"ill\" {{ reject \"no\" }}  {ask} }}")),
        ("people.any(|p| p.id == caller and p.note == \"ill\")", ask.to_string()),
        (
            "anyone",
            format!(
                "if people[caller] is some(me) {{ if me.note == \"ill\" {{ let one = [1].first()? }} }}
  {ask}"
            ),
        ),
        // In one turn of a loop, before the ask of the next.
        (
            "anyone",
            format!(
                "for i in 0..3 limit 3 {{
    {ask}
    if people[caller] is some(me) {{ if me.note == \"ill\" {{ reject \"no\" }} }}
  }}"
            ),
        ),
    ] {
        let program = effect(allow, &lines);
        refused(&program, "which tells helper a person's data, and says no purpose");
        passes(&program.replace("(\"hi\")", "(\"hi\") for support"));
        // What is no person's decides nothing to tell, and what comes before is not told what comes after.
        passes(&program.replace("note == \"ill\"", "days == 3").replace("for support locks", "locks"));
    }
    let after = format!("{ask}\n  if people[caller] is some(me) {{ if me.note == \"ill\" {{ reject \"no\" }} }}");
    passes(&effect("anyone", &after));
}

#[test]
fn a_name_of_a_line_of_a_value_is_sent_for_what_it_was_made_from() {
    for lines in [
        "let z = p.likes  helper.ask(z) for support",
        "var z = p.likes  helper.ask(z) for support",
        "var z = \"\"  z = p.likes  helper.ask(z) for support",
        "var z = \"\"  if p.likes == \"cars\" { z = \"yes\" }  helper.ask(z) for support",
        "var z = \"\"  for one in [p.likes] { z = helper.ask(one) for support }  z",
        "var z = \"\"
      for i in 0..3 {
        if p.likes == \"cars\" { break }
        z = z + \"x\"
      }
      helper.ask(z) for support",
        "let z = [p.likes].fold(\"\", |all, one| all + one)  helper.ask(z) for support",
    ] {
        let program = asks(&format!("if p.days > 0 {{ {lines} }} else {{ \"\" }}"));
        refused(&program, "helper.ask(...) sends Person.likes, which is kept for ads, for support");
        passes(
            &program
                .replace("for support", "for ads")
                .replace("note of id: Text for ads", "note of id: Text for support"),
        );
        passes(
            &program
                .replace("p.likes == ", "p.note == ")
                .replace("[p.likes]", "[p.note]")
                .replace("= p.likes", "= p.note"),
        );
    }
}

#[test]
fn a_row_that_is_chosen_among_many_is_sent_for_the_field_that_is_read() {
    let locks = |value: &str| asks(value).replace("for support, ads {", "for support, ads locks people {");
    let ask = |of: &str, field: &str| {
        locks(&format!("if {of} is some(q) {{ helper.ask(q.{field}) for support }} else {{ \"\" }}"))
    };
    for of in [
        "people.find(|q| q.days > 3)",
        "people.filter(|q| q.days > 3).first()",
        "people.min_by(|q| q.days)",
        "some(if p.days > 3 { p } else { people.max_by(|q| q.days).default(p) })",
    ] {
        passes(&ask(of, "note"));
        refused(&ask(of, "likes"), "helper.ask(...) sends Person.likes, which is kept for ads, for support");
        // What chose it is told with it.
        let by_likes = ask(&of.replace("q.days", "q.likes.length()"), "note");
        refused(&by_likes, "helper.ask(...) sends Person.likes, which is kept for ads, for support");
    }
    let made = |field: &str| {
        locks(&format!("helper.ask(people.map(|q| q.{field}).fold(\"\", |all, one| all + one)) for support"))
    };
    passes(&made("note"));
    refused(&made("likes"), "helper.ask(...) sends Person.likes, which is kept for ads, for support");
}

const PEOPLE: &str = "record Person {
  id: Id
  personal pay of id: Int
  city: Text
  home: Home
  friends: List[Id]
}
record Home { street: Text }
record Boss { id: Id  rate: Int }
shared people: List[Person] = []
shared bosses: List[Boss] = []
shared boss: Option[Id] = none
shared rates: Map[Id, Int] = [:]
shared told: Int = 0
";

// A total that an effect publishes, one that a pure does for it, and one that a pure names before it does.
fn publishes(params: &str, total: &str, rest: &str) -> [String; 3] {
    let (given, call) = if params.is_empty() { ("", "") } else { ("who: Id, n: Int", "who, n") };
    let pure = |body: &str| {
        format!(
            "{PEOPLE}{rest}
pure all({given}) -> Int {{ {body} }}
effect publish({given}) locks people locks bosses {{
  allow anyone
  told <- all({call})
}}"
        )
    };
    [
        format!(
            "{PEOPLE}{rest}
effect publish({given}) locks people locks bosses {{
  allow anyone
  told <- declassify({total})
}}"
        ),
        pure(&format!("declassify({total})")),
        pure(&format!(
            "var out = 0
  for i in 0..1 {{
    let total = {total}
    out = declassify(total)
  }}
  out"
        )),
    ]
}

#[test]
fn a_pure_publishes_what_an_effect_may() {
    for program in publishes("", "people.sum(|p| p.pay)", "") {
        passes(&program);
        let least = "a declassify counts 3 rows at least, as fewer can be read back to one of them";
        let few = |program: &str| {
            program.replace("p.pay))", "p.pay), 2)").replace("declassify(total)", "declassify(total, 2)")
        };
        refused(&few(&program), least);
        passes(&few(&program).replace(", 2)", ", 10)"));
        refused(
            &program.replace("people.sum(|p| p.pay)", "people.sum(|p| 1)"),
            "declassify needs a personal aggregate",
        );
        // Rows by their place, or more than once, are not those of a collection.
        for rows in [
            "(people + people)",
            "people.take(3)",
            "people.filter(|p| p.pay > 9).skip(1)",
            "people.sort_by(|p| p.pay).slice(0, 5)",
            "people.take_while(|p| p.pay > 9)",
            "people.flat_map(|p| [p, p])",
            "people.unique_by(|p| p.pay)",
        ] {
            refused(
                &program.replace("people.sum(", &format!("{rows}.sum(")),
                "declassify adds up a collection that the effect locks",
            );
        }
    }
    // What a pure is given is what the call brings: which rows, and which one to weigh.
    for total in
        ["people.filter(|p| p.pay > n).sum(|p| p.pay)", "people.sum(|p| if p.id == who { p.pay } else { 1000 })"]
    {
        for program in publishes("who, n", total, "") {
            refused(&program, "which the call brings, and could single one person out of the total");
        }
    }
    let rows = format!(
        "{PEOPLE}pure all(rows: List[Person]) -> Int {{ declassify(rows.sum(|p| p.pay)) }}
effect publish() locks people {{
  allow anyone
  told <- all(people)
}}"
    );
    refused(&rows, "declassify adds up a collection that the effect locks");
}

#[test]
fn only_an_effect_publishes() {
    let [_, by_a_pure, _] = publishes("", "people.sum(|p| p.pay)", "pure twice() -> Int { all() * 2 }");
    let view = "\nview Of(Boss) {\n  allow anyone\n  id\n  rate\n}\n";
    for (item, told) in [
        ("flow high(bosses) as Of where rate > twice()", "twice publishes a total with declassify"),
        ("invariant all() < 100", "all publishes a total with declassify"),
        ("shared first: Int = all()", "all publishes a total with declassify"),
        ("invariant declassify(people.sum(|p| p.pay)) < 100", "declassify"),
    ] {
        refused(&format!("{by_a_pure}{view}{item}"), told);
        refused(&format!("{by_a_pure}{view}{item}"), "is only available inside an effect");
    }
}

#[test]
fn a_total_singles_out_no_one_by_what_names_them() {
    let pay = |test: &str| format!("people.sum(|p| if {test} {{ p.pay }} else {{ 1000 }})");
    let singles = |total: &str, rest: &str, tested: &str| {
        for program in publishes("", total, rest) {
            refused(&program, &format!("declassify tests {tested}, "));
            refused(&program, "which singles one person out of the total");
        }
    };
    singles(&pay("p.id.short() == \"abc\""), "", "p.id");
    singles(&pay("\"{p.id}\" == \"abc\""), "", "p.id");
    singles(&pay("p.friends.any(|f| f == p.id)"), "", "f");
    singles(&pay("people.first() is some(q) and p == q"), "", "p");
    singles(&pay("people.any(|q| q == p)"), "", "q");
    singles(&pay("bosses[p.id] is some"), "", "p.id");
    singles(&pay("bosses[p.id] is none"), "", "p.id");
    singles(&pay("bosses[p.id] is some(b)"), "", "p.id");
    singles(&pay("rates[p.id] is some"), "", "p.id");
    singles(&pay("match bosses[p.id] { some(b) -> true, none -> false }"), "", "p.id");
    singles("people.filter(|p| bosses[p.id] is some).sum(|p| p.pay)", "", "p.id");
    // One a function of a map finds is asked for by the name the next gives it.
    singles("people.map(|p| (p.pay, bosses[p.id])).filter(|(_, b)| b is some).sum(|(pay, _)| pay)", "", "p.id");
    singles("people.filter(|p| p.pay > 3).map(|p| bosses[p.id]).count(|b| b is some)", "", "p.id");
    singles("people.sum(|p| if boss is some(b) { p.pay * [p.id: 1][b].default(0) } else { 0 })", "", "b");
    // In a pure it calls too, and in one that gives the row it finds.
    singles(&pay("leads(p)"), "pure leads(p: Person) -> Bool { bosses[p.id] is some }", "p.id");
    singles(&pay("found(p.id) is some"), "pure found(id: Id) -> Option[Boss] { bosses[id] }", "id");
    singles(&pay("tag(p) == \"abc\""), "pure tag(p: Person) -> Text { p.id.short() }", "p.id");
    // And by a `?` that finds the row, and reads nothing of it.
    singles(
        &pay("led(p) is some"),
        "pure led(p: Person) -> Option[Int] {\n  let b = bosses[p.id]?\n  some(1)\n}",
        "p.id",
    );
    let rated = "pure led(p: Person) -> Option[Int] {\n  let b = bosses[p.id]?\n  some(b.rate)\n}";
    let read = "pure led(p: Person) -> Option[Int] { some(bosses[p.id]?.rate) }";
    for rest in [rated, read] {
        for program in publishes("", &pay("led(p) is some"), rest) {
            passes(&program);
        }
    }
    // By what many share, by what the state says of the row, and by a row that holds no Id.
    for total in [
        &pay("p.city == \"Rome\""),
        &pay("p.friends.length() > 3"),
        &pay("(p.home == Home { street: \"Main\" })"),
        &pay("bosses[p.id] is some(b) and b.rate > 3"),
        &pay("match bosses[p.id] { some(b) -> b.rate > 3, none -> false }"),
        "people.sum(|p| p.pay * rates[p.id].default(1))",
        "people.filter(|p| rates[p.id] is some).sum(|p| p.pay * rates[p.id].default(0))",
    ] {
        for program in publishes("", total, "") {
            passes(&program);
        }
    }
}

#[test]
fn a_total_of_a_screen_reads_the_state_through_a_pure_as_every_window_sees_it() {
    let app = "record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text
  days: Int
}
export shared tickets: List[Ticket] = []
view Row(Ticket) {
  allow anyone
  id
  owner
  days
  note
}
export flow rows(tickets) as Row
export pure length_of(id: Id) -> Int { if tickets[id] is some(t) { t.note.length() } else { 0 } }
export pure days_of(id: Id) -> Int { if tickets[id] is some(t) { t.days } else { 0 } }
export pure own_length(who: Id) -> Int { tickets.filter(|t| t.owner == who).sum(|t| t.note.length()) }
effect clear() locks tickets {
  allow caller == operator
  tickets <- []
}";
    let shown = |read: &str, total: &str| {
        let home = format!(
            "<skelpy setup screen home>
  import app {{ rows, {read} }}
</skelpy>

<template>
  <main>
    <p>{{{total}}}</p>
  </main>
</template>
"
        );
        let mut tree = MapTree::default();
        tree.files.insert("Home.skyview".to_string(), home);
        let about = "{ \"name\": \"totals\", \"version\": \"0.1.0\", \"main\": \"app.sky\" }";
        tree.files.insert("sky.json".to_string(), about.to_string());
        match resolve_program(app, &tree, "app.sky", false).0 {
            Ok(_) => None,
            Err(Failure::Mistake(mistake)) => Some(mistake.reason.clone()),
            Err(Failure::Said(why)) => panic!("{why}"),
        }
    };
    let found = shown("length_of", "rows.sum(|r| length_of(r.id))").expect("let through");
    assert!(found.contains("what length_of reads is personal, and a sum of rows would tell the window"), "{found}");
    // What is no person's, and the caller's own.
    assert_eq!(shown("days_of, own_length", "rows.sum(|r| days_of(r.id) + own_length(caller))"), None);
}

#[test]
fn a_copy_is_not_compared_with_what_it_copies_by_what_is_given_it() {
    let program = |rest: &str, test: &str| {
        format!(
            "shared price = 5
replica listed of price = 5
shared out = 0
pure same(n: Int) -> Bool {{ n == price }}
pure alike(a: Int, b: Int) -> Bool {{ a == b }}
{rest}
effect act(n: Int) reads listed {{
  allow anyone
  let is_price = |k: Int| k == price
  if {test} {{ out <- 1 }}
}}"
        )
    };
    let compared = "listed is a replica of price, and it is not compared with it";
    let mixes = |rest: &str, test: &str, why: &str| refused(&program(rest, test), why);
    mixes("", "same(listed)", compared);
    mixes("", "same(listed + 1)", compared);
    mixes("", "alike(listed, price)", compared);
    mixes("", "is_price(listed)", compared);
    mixes("", "[listed].any(is_price)", compared);
    mixes("pure round(n: Int) -> Bool { let m = n * 2  same(m) }", "round(listed)", compared);
    mixes("pure is_listed(n: Int) -> Bool { listed == n }", "is_listed(price)", compared);
    mixes("pure by(n: Int, f: pure(Int) -> Bool) -> Bool { f(n) }", "by(listed, |k| k == price)", compared);
    mixes(
        "pure off(n: Int) -> Int { var m = 0  for i in 0..2 { m = m + n }  m - price }",
        "off(listed) == 0",
        "listed is a replica of price, and it is not combined with it",
    );
    // What is current is compared with what is, a copy with a number, and the two are shown beside one another.
    for (rest, test) in [
        ("", "same(n) and same(price) and is_price(n) and listed > 3"),
        ("", "alike(listed, 3) and alike(price, n)"),
        ("pure both(n: Int) -> Text { \"{n} and {price}\" }", "both(listed) == \"5 and 5\""),
        ("pure most(n: Int) -> Int { if price > 3 { n } else { 0 } }", "most(listed) > 3"),
    ] {
        passes(&program(rest, test));
    }
}
