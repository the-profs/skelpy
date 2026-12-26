//! A person's value followed through the lines of a pure, its `var`s and loops, a function, and a recursion
//! (docs/design/personal.md): what is that person's own is let through, and every way round is refused.

use skelpy_core::check::compile::compile;
use skelpy_core::syntax::parser::parse;
use std::fmt::Write;
use std::time::{Duration, Instant};

const RECORDS: &str = "
record Ticket {
  id: Id
  owner: Id
  personal note of owner: Text
  days: Int
}

shared tickets: List[Ticket] = []
";

// The first mistake of a program with these declarations, or none.
fn mistake(program: &str) -> Option<String> {
    let text = format!("{RECORDS}{program}");
    parse(&text, None).and_then(compile).err().map(|mistake| mistake.reason.clone())
}

fn passes(program: &str) {
    assert_eq!(mistake(program), None, "{program}");
}

fn refused(program: &str, why: &str) {
    let found = mistake(program).unwrap_or_else(|| panic!("let through:\n{program}"));
    assert!(found.contains(why), "{found}\n{program}");
}

const NEEDS: &str = "a personal value needs a personal field";

// An effect that puts what a pure gives in the caller's own row, and one that puts it where everyone reads it.
fn into_own(pure: &str, value: &str) -> String {
    format!(
        "{pure}
effect gather(id: Id) locks tickets {{
  allow caller != operator
  if tickets[id] is some(own) and own.owner == caller {{ tickets[id].note <- {value} }}
}}"
    )
}

fn into_open(pure: &str, value: &str) -> String {
    format!(
        "{pure}
effect gather(id: Id) locks tickets {{
  allow caller == operator
  tickets[id].days <- {value}
}}"
    )
}

#[test]
fn a_row_made_by_lines_keeps_the_note_of_its_owner() {
    passes(
        "pure shut(t: Ticket) -> Ticket {
  let was = t.note
  var note = was
  if note == \"\" { note = \"-\" }
  Ticket { id: t.id, owner: t.owner, note: note, days: 0 }
}
effect end(id: Id) {
  allow caller == operator
  if tickets[id] is some(t) { tickets[id] <- shut(t) }
}",
    );
}

#[test]
fn a_loop_gathers_the_notes_of_one_person_and_no_others() {
    let gathers = |test: &str| {
        into_own(
            &format!(
                "pure notes(rows: List[Ticket], who: Id) -> Text {{
  var said = \"\"
  for t in rows {{
    {test}
    said = \"{{said}} {{t.note}}\"
  }}
  said
}}"
            ),
            "notes(tickets, caller)",
        )
    };
    passes(&gathers("if t.owner != who { continue }"));
    passes(&gathers("if t.owner == who { } else { continue }"));
    let of_others = "note is written as personal data of tickets[id].owner, and is made from that of t.owner";
    refused(&gathers(""), of_others);
    refused(&gathers("if t.owner == who { continue }"), of_others);
    refused(&gathers("if t.days == 0 { continue }"), of_others);
    // The same as one expression.
    let one =
        |test: &str| into_own("", &format!("tickets.fold(\"\", |all, t| if {test} {{ all + t.note }} else {{ all }})"));
    passes(&one("t.owner == caller"));
    refused(&one("t.owner != caller"), of_others);
}

#[test]
fn what_a_turn_keeps_is_not_of_the_row_of_the_next() {
    let shifts = |body: &str| {
        format!(
            "pure shifted(rows: List[Ticket]) -> List[Ticket] {{
  {body}
}}"
        )
    };
    let of_another = "note is written as personal data of t.owner";
    refused(
        &shifts(
            "var made: List[Ticket] = []
  var last = \"\"
  for t in rows {
    made = made + [Ticket { id: t.id, owner: t.owner, note: last, days: 0 }]
    last = t.note
  }
  made",
        ),
        of_another,
    );
    refused(
        &shifts(
            "rows.fold((\"\", []), |was, t|
    (t.note, was.1 + [Ticket { id: t.id, owner: t.owner, note: was.0, days: 0 }])
  ).1",
        ),
        of_another,
    );
    // Within its turn it is.
    passes(&shifts(
        "var made: List[Ticket] = []
  for t in rows {
    var note = t.note
    if note == \"\" { note = \"-\" }
    made = made + [Ticket { id: t.id, owner: t.owner, note: note, days: 0 }]
  }
  made",
    ));
    // A `var` of rows holds one and then another.
    refused(
        "pure swapped(a: Ticket, b: Ticket) -> Ticket {
  var row = a
  let note = row.note
  row = b
  Ticket { id: row.id, owner: row.owner, note: note, days: 0 }
}",
        "note is written as personal data of",
    );
}

#[test]
fn a_condition_on_a_note_is_in_all_it_decides() {
    for body in [
        // The value of a branch, and of a `var` one sets.
        "if t.note == \"ill\" { 1 } else { 0 }",
        "var days = 0
  if t.note == \"ill\" { days = 1 }
  days",
        // How many turns are done.
        "var n = 0
  for i in 0..9 {
    if t.note == \"ill\" { break }
    n = n + 1
  }
  n",
        "var n = 0
  for i in 0..9 {
    if t.note == \"ill\" { continue }
    n = n + 1
  }
  n",
        "var n = 0
  for i in 0..t.note.length() { n = n + 1 }
  n",
        "var n = 0
  while n < 9 and t.note != \"ill\" { n = n + 1 }
  n",
        // Whether a line after it is reached.
        "if t.note == \"ill\" { return 1 }
  0",
        "for i in 0..9 {
    let next = if t.note == \"ill\" { return i } else { i }
  }
  0",
        "for i in 0..9 {
    if t.note == \"ill\" { break }
    if i > 3 { return 1 }
  }
  0",
        // What a function reads of what it was made beside.
        "let read = |n: Int| if t.note == \"ill\" { n } else { 0 }
  read(1)",
        "let row = Ticket { id: t.id, owner: t.owner, note: if t.note == \"ill\" { return 1 } else { \"\" }, days: 0 }
  row.days",
    ] {
        let program = format!(
            "pure days_of(t: Ticket) -> Int {{
  {body}
}}
effect count(id: Id) {{
  allow caller == operator
  if tickets[id] is some(t) {{ tickets[id].days <- days_of(t) }}
}}"
        );
        refused(&program, NEEDS);
        // What is not a person's decides as it likes.
        passes(
            &program
                .replace("t.note.length()", "t.days")
                .replace("t.note == \"ill\"", "t.days == 3")
                .replace("t.note != \"ill\"", "t.days != 3"),
        );
    }
}

#[test]
fn a_question_mark_tells_what_it_found() {
    let asks = |what: &str| {
        into_open(
            &format!(
                "pure known(t: Ticket) -> Option[Int] {{
  let found = {what}
  some(1)
}}"
            ),
            "if tickets[id] is some(t) and known(t) is some(n) { n } else { 0 }",
        )
    };
    refused(&asks("[t.note].find(|note| note == \"ill\")?"), NEEDS);
    passes(&asks("[t.days].find(|days| days == 3)?"));
}

#[test]
fn a_function_reads_a_note_for_whoever_calls_it() {
    let picks = "pure pick(t: Ticket, of: pure(Ticket) -> Int) -> Int { of(t) }";
    let counts = |of: &str| into_open(picks, &format!("if tickets[id] is some(t) {{ pick(t, {of}) }} else {{ 0 }}"));
    refused(&counts("|row| row.note.length()"), NEEDS);
    passes(&counts("|row| row.days"));
    // One that is given back holds what it was made with.
    let holds = "pure held(note: Text) -> pure(Int) -> Int { |n| note.length() + n }";
    refused(&into_open(holds, "if tickets[id] is some(t) { let count = held(t.note)  count(1) } else { 0 }"), NEEDS);
    // A function works on the caller's own as any pure does.
    let tidies = "pure tidied(text: Text, by: pure(Text) -> Text) -> Text { by(by(text)) }";
    passes(&into_own(tidies, "tidied(own.note, |text| text.trim())"));
    refused(
        &into_own(tidies, "tidied(own.note, |text| text + tickets.fold(\"\", |all, t| all + t.note))"),
        "is made from that of t.owner",
    );
    // A record it makes is held to the rule of any other.
    refused(
        "pure given(rows: List[Ticket], to: Id) -> Bool {
  let moved = |t: Ticket| Ticket { id: t.id, owner: to, note: t.note, days: 0 }
  rows.any(|t| moved(t).days == 0)
}",
        "note is written as personal data of to, and is made from that of t.owner",
    );
}

// What a `filter` or a `find` asks of whose a row is, is known of the rows it gives, wherever they are read.
#[test]
fn the_rows_that_are_asked_to_be_of_one_person_are_that_person_s() {
    let mine = "tickets.filter(|t| t.owner == caller)";
    let joined = "fold(\"\", |all, t| all + t.note)";
    for value in [
        &format!("{mine}.{joined}"),
        &format!("{mine}.filter(|t| t.days > 3).{joined}"),
        &format!("{mine}.map(|t| t.note).fold(\"\", |all, note| all + note)"),
        &format!("tickets.filter(|t| t.days > 3 and t.owner == caller).{joined}"),
        &format!("if true {{ let rows = {mine}  rows.{joined} }} else {{ \"\" }}"),
        &format!("if {mine}.first() is some(t) {{ t.note }} else {{ \"\" }}"),
        &format!("if {mine}.max_by(|t| t.days) is some(t) {{ t.note }} else {{ \"\" }}"),
        "if tickets.find(|t| t.owner == caller) is some(t) { t.note } else { \"\" }",
    ] {
        passes(&into_own("", value));
    }
    // Some of them are someone else's.
    for value in [
        &format!("tickets.filter(|t| t.owner != caller).{joined}"),
        &format!("tickets.filter(|t| t.days > 3).{joined}"),
        &format!("tickets.filter(|t| t.owner == caller or t.days > 3).{joined}"),
        &format!("tickets.filter(|t| {{ if t.days > 3 {{ return true }}\n t.owner == caller }}).{joined}"),
        &format!("({mine} + tickets).{joined}"),
        &format!(
            "{mine}.map(|t| tickets.filter(|o| o.days == t.days).fold(\"\", |all, o| all + o.note)).fold(\"\", |all, one| all + one)"
        ),
        "if tickets.find(|t| t.days > 3) is some(t) { t.note } else { \"\" }",
    ] {
        refused(&into_own("", value), "is made from that of");
    }
    // In the lines of a pure, of whoever it is given.
    let lines = |lines: &str| {
        let pure = format!("pure notes(who: Id) -> Text {{\n  var all = \"\"\n  {lines}\n  all\n}}");
        into_own(&pure, "notes(caller)")
    };
    passes(&lines("for t in tickets.filter(|t| t.owner == who) { all = all + t.note }"));
    passes(&lines("let rows = tickets.filter(|t| t.owner == who)\n  for t in rows { all = all + t.note }"));
    refused(&lines("for t in tickets.filter(|t| t.days > 3) { all = all + t.note }"), "is made from that of");
    refused(
        &lines(
            "var rows = tickets.filter(|t| t.owner == who)\n  for n in 0..2 {\n    for t in rows { all = all + t.note }\n    rows = tickets\n  }",
        ),
        "is made from that of",
    );
    // And what is theirs is not for everyone.
    refused(&into_open("", &format!("{mine}.sum(|t| t.note.length())")), NEEDS);
}

// So it is past the methods that keep some of the rows, put them in another order, or put something beside each.
#[test]
fn whose_a_row_is_goes_with_it_through_each_method_of_a_list() {
    let mine = "tickets.filter(|t| t.owner == caller)";
    let joined = "fold(\"\", |all, t| all + t.note)";
    for value in [
        &format!("{mine}.take(3).{joined}"),
        &format!("{mine}.skip(1).take(3).{joined}"),
        &format!("tickets.skip(1).filter(|t| t.owner == caller).{joined}"),
        &format!("tickets.take_while(|t| t.owner == caller).{joined}"),
        &format!("{mine}.skip_while(|t| t.days > 3).{joined}"),
        &format!("{mine}.sort_by(|t| t.days).{joined}"),
        &format!("{mine}.sort_by(|t| t.note).{joined}"),
        &format!("{mine}.unique_by(|t| t.days).{joined}"),
        &format!("if true {{ let rows = {mine}.sort_by(|t| t.days).take(2)  rows.{joined} }} else {{ \"\" }}"),
        &format!("if {mine}.take(3).last() is some(t) {{ t.note }} else {{ \"\" }}"),
        &format!("{mine}.enumerate().fold(\"\", |all, (at, t)| if at > 0 {{ all + t.note }} else {{ all }})"),
        &format!("{mine}.enumerate().filter(|(at, _)| at > 0).fold(\"\", |all, pair| all + pair.1.note)"),
        "tickets.enumerate().filter(|(_, t)| t.owner == caller).fold(\"\", |all, (_, t)| all + t.note)",
        &format!("{mine}.zip({mine}).fold(\"\", |all, (a, b)| all + a.note + b.note)"),
        &format!("{mine}.zip(tickets).fold(\"\", |all, (a, _)| all + a.note)"),
        &format!("{mine}.filter_map(|t| if t.days > 3 {{ some(t.note) }} else {{ none }}).join(\", \")"),
        &format!("{mine}.flat_map(|t| [t.note, t.note]).join(\", \")"),
        &format!("{mine}.map(|t| t.note).sort().join(\", \")"),
        &format!("{mine}.map(|t| t.note).min().default(\"\")"),
        &format!(
            "{mine}.map(|t| t.note).group_by(|note| note.length()).map_values(|all| all.join(\"\")).values().join(\"\")"
        ),
    ] {
        passes(&into_own("", value));
    }
    for value in [
        &format!("tickets.take(3).{joined}"),
        &format!("tickets.sort_by(|t| t.days).{joined}"),
        &format!("tickets.unique_by(|t| t.owner).{joined}"),
        &format!("tickets.skip_while(|t| t.owner == caller).{joined}"),
        &format!("tickets.take_while(|t| t.owner != caller).{joined}"),
        &format!("{mine}.zip(tickets).fold(\"\", |all, (_, b)| all + b.note)"),
        "tickets.enumerate().fold(\"\", |all, (_, t)| all + t.note)",
        "tickets.filter_map(|t| if t.days > 3 { some(t.note) } else { none }).join(\", \")",
        &format!("{mine}.flat_map(|t| tickets.map(|o| o.note)).join(\", \")"),
        "tickets.map(|t| t.note).max().default(\"\")",
        "tickets.map(|t| t.note).sort().take(1).join(\"\")",
    ] {
        refused(&into_own("", value), "is made from that of");
    }
    // What a note decides is not for everyone: which rows are kept, their order, how they are put together, and whether
    // one is the same as another.
    for value in [
        "tickets.sort_by(|t| t.note).first().default(own_of(tickets)).days",
        "tickets.group_by(|t| t.note.length()).length()",
        "tickets.unique_by(|t| t.note).length()",
        "tickets.take_while(|t| t.note == \"\").length()",
        "tickets.find_index(|t| t.note == \"ill\").default(0)",
        "tickets.take(tickets.count(|t| t.note == \"ill\")).length()",
        "tickets.partition(|t| t.note == \"ill\").0.length()",
        "tickets.map(|t| t.note).join(\"\").length()",
        "if tickets.has(own_of(tickets)) { 1 } else { 0 }",
        "tickets.index_of(own_of(tickets)).default(0)",
    ] {
        let own_of =
            "pure own_of(rows: List[Ticket]) -> Ticket { if rows.first() is some(t) { t } else { own_of(rows) } }";
        refused(&into_open(own_of, value), NEEDS);
    }
    for value in [
        "tickets.sort_by(|t| t.days).take(2).sum(|t| t.days)",
        "tickets.group_by(|t| t.days).length()",
        "tickets.enumerate().sum(|(at, t)| at * t.days)",
        "tickets.zip(tickets.skip(1)).count(|(a, b)| a.days < b.days)",
        "tickets.map(|t| t.owner).unique().length()",
    ] {
        passes(&into_open("", value));
    }
}

#[test]
fn a_pure_that_calls_itself_gives_what_it_reads_on_the_way() {
    let longest = "pure longest(rows: List[Ticket], at: Int) -> Int {
  let rest = rows.filter(|t| t.days > at)
  if rest.first() is some(t) { t.note.length() + longest(rest, t.days) } else { 0 }
}";
    refused(&into_open(longest, "longest(tickets, 0)"), NEEDS);
    passes(&into_open(&longest.replace("t.note.length()", "t.days"), "longest(tickets, 0)"));
    // Through one another.
    let round = "pure even(t: Ticket, n: Int) -> Int { if n == 0 { 0 } else { odd(t, n - 1) } }
pure odd(t: Ticket, n: Int) -> Int { if n == 0 { t.note.length() } else { even(t, n - 1) } }";
    refused(&into_open(round, "if tickets[id] is some(t) { even(t, 3) } else { 0 }"), NEEDS);
    // One that is given the caller's own text gives it back.
    let trims = "pure cut(text: Text, n: Int) -> Text { if n == 0 { text } else { cut(text.trim(), n - 1) } }";
    passes(&into_own(trims, "cut(own.note, 3)"));
    // One that reads the state itself reads it where its call says.
    let finds = "pure note_of(id: Id, n: Int) -> Text {
  if n > 0 { note_of(id, n - 1) } else if tickets[id] is some(t) { t.note } else { \"\" }
}";
    passes(&into_own(finds, "note_of(id, 3)"));
    refused(
        &into_own(finds, "tickets.fold(\"\", |all, t| all + note_of(t.id, 3))"),
        "is made from that of tickets[t.id].owner",
    );
}

#[test]
fn a_row_given_to_someone_else_does_not_take_the_note_with_it() {
    let gives = |lines: &str| {
        format!(
            "effect give(id: Id, to: Id) locks tickets {{
  allow caller == operator
  if tickets[id] is some(t) {{
    let note = t.note
    {lines}
    tickets[id].note <- note
  }}
}}
effect empty(id: Id, to: Id) {{
  allow caller == operator
  tickets[id] <- Ticket {{ id: id, owner: to, note: \"\", days: 0 }}
}}"
        )
    };
    let of_another = "note is written as personal data of tickets[id].owner";
    refused(&gives("tickets[id] <- Ticket { id: id, owner: to, note: \"\", days: 0 }"), of_another);
    refused(&gives("if t.days > 3 { tickets[id] <- Ticket { id: id, owner: to, note: \"\", days: 0 } }"), of_another);
    refused(&gives("empty(id, to)"), of_another);
    passes(&gives("tickets[id] <- Ticket { id: id, owner: t.owner, note: \"\", days: 0 }"));
    passes(&gives("tickets[id].days <- 3"));
    // A row that was not there is given to no one else.
    let splits = |id: &str| {
        format!(
            "record Order {{ id: Id }}
record Line of Order {{ id: Id, owner: Id, personal note of owner: Text }}
shared orders: List[Order] = []
shared lines: List[Line] = []
effect split(order: Id, id: Id, to: Id) locks orders[order] {{
  allow caller == operator
  if lines[id] is some(line) {{
    let note = line.note
    let made = Id.new()
    lines[{id}] <- Line {{ id: {id}, owner: to, note: \"\" }}
    lines[id].note <- note
  }}
}}"
        )
    };
    passes(&splits("made"));
    refused(&splits("id"), "note is written as personal data of lines[id].owner");
}

#[test]
fn a_message_says_what_it_carries_however_it_was_made() {
    let sends = |pure: &str, sent: &str| {
        format!(
            "{pure}
effect file(who: Id, id: Id, personal note of who: Text) {{
  allow caller == clock
  if tickets[id] is some(t) and t.owner == who {{ tickets[id].note <- note }}
}}
effect log(what: Text) {{ allow caller == clock }}
effect write(id: Id, note: Text) {{
  allow tickets[id] is some(t) and t.owner == caller
  tickets[id].note <- note
  after 0.ms log({sent})
}}"
        )
    };
    let kept = "note is written as a person's, and goes to log in a message";
    refused(&sends("", "note"), kept);
    passes(&sends("", "\"done\""));
    let looped = "pure put(text: Text) -> Text {
  var last = \"\"
  while last.length() < 3 { last = last + text }
  last
}";
    refused(&sends(looped, "put(note)"), kept);
    let decided = "pure said(text: Text) -> Text {
  for i in 0..9 { if text.length() == i { return \"yes\" } }
  \"no\"
}";
    refused(&sends(decided, "said(note)"), kept);
    refused(&sends("pure by(text: Text, f: pure(Text) -> Text) -> Text { f(text) }", "by(note, |t| t.trim())"), kept);
    refused(
        &sends(
            "pure again(text: Text, n: Int) -> Text { if n == 0 { text } else { again(text, n - 1) } }",
            "again(note, 3)",
        ),
        kept,
    );
}

// Of what it is given, a message is told what its lists were made from, a part at a time.
#[test]
fn a_message_says_what_it_carries_through_each_method_of_a_list() {
    let sends = |sent: &str| {
        format!(
            "record Line {{ name: Text  note: Text }}
effect log(what: Text) {{ allow caller == clock }}
effect write(id: Id, note: Text, lines: List[Line]) {{
  allow tickets[id] is some(t) and t.owner == caller
  tickets[id].note <- note + lines.map(|l| l.note).join(\"\")
  after 0.ms log({sent})
}}"
        )
    };
    for sent in [
        "lines.take(2).map(|l| l.name).join(\"\")",
        "lines.sort_by(|l| l.name).skip(1).map(|l| l.name).join(\"\")",
        "lines.enumerate().map(|(at, l)| if at > 0 { l.name } else { \"\" }).join(\"\")",
        "lines.zip([1, 2]).map(|(l, n)| if n > 1 { l.name } else { \"\" }).join(\"\")",
        "lines.partition(|l| l.name == \"\").1.map(|l| l.name).join(\"\")",
        "lines.min_by(|l| l.name).default(Line { name: \"\", note: \"\" }).name",
        "lines.filter_map(|l| if l.name != \"\" { some(l.name) } else { none }).join(\"\")",
    ] {
        passes(&sends(sent));
    }
    for sent in [
        "[note].take(1).join(\"\")",
        "[\"a\"].take(note.length()).join(\"\")",
        "[note].enumerate().map(|(_, n)| n).join(\"\")",
        "[1].zip([note]).map(|(_, n)| n).join(\"\")",
        "[\"a\"].zip([note]).map(|(a, _)| a).join(note)",
        "[\"a\", \"b\"].sort_by(|a| note.contains(a)).join(\"\")",
        "[note].sort().reverse().join(\"\")",
        "[\"a\"].group_by(|a| note).keys().join(\"\")",
        "[[note]].flat_map(|n| n).chunks(1).first().default([]).join(\"\")",
        "lines.sort_by(|l| l.note).map(|l| l.name).join(\"\")",
        "lines.enumerate().map(|(_, l)| l.note).join(\"\")",
        "lines.partition(|l| l.note == \"\").1.map(|l| l.name).join(\"\")",
        "lines.unique_by(|l| l.note).map(|l| l.name).join(\"\")",
        "lines.map(|l| l.note).max().default(\"\")",
        "(\"a\", note).1",
    ] {
        refused(&sends(sent), "is written as a person's, and goes to log in a message");
    }
}

#[test]
fn a_row_goes_in_no_message_however_it_was_made() {
    let sends = |sent: &str| {
        format!(
            "pure same(t: Ticket) -> Ticket {{ t }}
pure by(t: Ticket, f: pure(Ticket) -> Ticket) -> Ticket {{ f(t) }}
effect take(t: Ticket) {{ allow caller == clock }}
effect undo(id: Id) {{ allow caller == clock }}
effect send(id: Id) {{
  allow caller == operator
  if tickets[id] is some(t) {{
    let picked = if t.days > 3 {{ t }} else {{ same(t) }}
    after 0.ms take({sent}) key id else undo(id)
  }}
}}"
        )
    };
    for sent in [
        "t",
        "picked",
        "same(t)",
        "by(t, |t| t)",
        "if t.days > 3 { t } else { t }",
        "if t.days > 3 { let u = t  u } else { t }",
    ] {
        refused(&sends(sent), "a row needs a message");
    }
    refused(&sends("Ticket { id: id, owner: id, note: \"\", days: 1 }"), "a record needs a message");
    passes(&sends("t.days").replace("take(t: Ticket)", "take(days: Int)"));
}

// A `break` or a `continue` inside a value, reached or not by what a note says, in each place that decides it.
const CUTS: [&str; 9] = [
    "let x = if t.note == \"ill\" { break } else { 1 }",
    "let x = if t.note == \"ill\" { continue } else { 1 }",
    "let x = if i >= 0 { let y = if t.note == \"ill\" { break } else { 1 }  y } else { 1 }",
    "let x = match t.note == \"ill\" {
      true -> { break }
      false -> 1
    }",
    "let x = match i {
      k if t.note == \"ill\" -> break
      _ -> 2
    }",
    "let x = t.note == \"ill\" and if i >= 0 { break } else { true }",
    "let x = t.note != \"ill\" or if i >= 0 { break } else { true }",
    "let x = [5][t.note.length()].default(if i >= 0 { break } else { 0 })",
    "let x = [t.note].find(|note| note == \"ill\").default(if i >= 0 { break } else { \"\" })",
];

// Each of them in a program that a note may not decide, and the same decided by what is no person's.
fn cuts(program: impl Fn(&str) -> String, why: &str) {
    for cut in CUTS {
        refused(&program(cut), why);
        let days = cut
            .replace("[t.note].find(|note| note == \"ill\").default(if i >= 0 { break } else { \"\" })", "t.days")
            .replace("t.note.length()", "t.days")
            .replace("t.note == \"ill\"", "t.days == 3")
            .replace("t.note != \"ill\"", "t.days != 3");
        passes(&program(&days));
    }
}

#[test]
fn a_break_inside_a_value_tells_what_decided_it() {
    let turns = |cut: &str| {
        format!(
            "pure turns(t: Ticket) -> Int {{
  var n = 0
  for i in 0..2 {{
    {cut}
    n = n + 1
  }}
  n
}}"
        )
    };
    // To whoever reads a row, to whoever calls, and to the window of anyone.
    let decided = "a personal condition cannot write tickets[id].days, which others see";
    cuts(
        |cut| {
            format!(
                "{}
effect count(id: Id) {{
  allow caller == operator
  if tickets[id] is some(t) and turns(t) == 0 {{ tickets[id].days <- 1 }}
}}",
                turns(cut)
            )
        },
        decided,
    );
    cuts(
        |cut| {
            format!(
                "{}
effect open(id: Id) {{
  allow tickets[id] is some(t) and turns(t) == 2
  tickets[id].days <- 1
}}",
                turns(cut)
            )
        },
        "an allow cannot read a personal value",
    );
    cuts(
        |cut| {
            format!(
                "view Row(Ticket) {{ allow anyone  id }}
pure well(row: Id) -> Bool {{
  var fine = false
  for i in 0..1 {{
    let t = if tickets[row] is some(held) {{ held }} else {{ return false }}
    {cut}
    fine = true
  }}
  fine
}}
flow rows(tickets) as Row limit 10 where well(id)"
            )
        },
        "what well reads is personal, and which rows a window gets",
    );
    // To the person another row is of, and to the log.
    cuts(
        |cut| {
            into_own(
                &format!(
                    "pure marks(rows: List[Ticket]) -> Text {{
  var said = \"\"
  var i = 0
  for t in rows {{
    {cut}
    said = said + \"x\"
  }}
  said
}}"
                ),
                "marks(tickets)",
            )
        },
        "note is written as personal data of tickets[id].owner, and is made from that of t.owner",
    );
    cuts(
        |cut| {
            format!(
                "{}
effect log(what: Int) {{ allow caller == clock }}
effect write(id: Id, note: Text, days: Int) {{
  allow tickets[id] is some(t) and t.owner == caller
  tickets[id].note <- note
  after 0.ms log(turns(note, days))
}}",
                turns(&cut.replace("t.note", "note").replace("|note| note", "|one| one").replace("t.days", "days"))
                    .replace("(t: Ticket)", "(note: Text, days: Int)")
            )
        },
        "note is written as a person's, and goes to log in a message",
    );
}

#[test]
fn a_break_inside_a_value_of_an_effect_tells_it_too() {
    let decided = "a personal condition cannot write tickets[id].days, which others see";
    cuts(
        |cut| {
            format!(
                "effect count(id: Id) {{
  allow caller == operator
  if tickets[id] is some(t) {{
    let turns = if t.days >= 0 {{
      var n = 0
      for i in 0..2 {{
        {cut}
        n = n + 1
      }}
      n
    }} else {{ 0 }}
    if turns == 0 {{ tickets[id].days <- 1 }}
  }}
}}"
            )
        },
        decided,
    );
    // How many turns a `for` of the effect does is seen by what each does.
    cuts(
        |cut| {
            format!(
                "effect count(id: Id) {{
  allow caller == operator
  if tickets[id] is some(t) {{
    for x in (if t.days >= 0 {{
      var made = [1]
      for i in 0..2 {{
        {cut}
        made = made + [i]
      }}
      made
    }} else {{ [1] }}) limit 5 {{ tickets[id].days <- 1 }}
  }}
}}"
            )
        },
        decided,
    );
}

#[test]
fn a_function_is_not_called_once_what_it_reads_was_given_to_someone_else() {
    let gives = |made: &str, before: &str, after: &str, written: &str| {
        format!(
            "pure note_of(id: Id) -> Text {{ if tickets[id] is some(t) {{ t.note }} else {{ \"\" }} }}
effect empty(id: Id, to: Id) locks tickets {{
  allow anyone
  tickets[id] <- Ticket {{ id: id, owner: to, note: \"\", days: 0 }}
}}
effect give(id: Id, other: Id) locks tickets {{
  allow tickets[id] is some(t) and t.owner == caller
  if tickets.find(|row| row.id == other) is some(v) {{
    {before}
    let read = {made}
    {after}
    {written}
  }}
}}"
        )
    };
    let theirs = "tickets[id] <- Ticket { id: id, owner: v.owner, note: v.note, days: 0 }";
    let row = "tickets[id] <- Ticket { id: id, owner: caller, note: read(1), days: 0 }";
    let of_the_state = "|n: Int| if tickets[id] is some(row) { row.note } else { \"\" }";
    let old = "read reads tickets when it is called, and rows of it were written whole since read was made";
    refused(&gives(of_the_state, "", theirs, row), old);
    refused(&gives("|n: Int| note_of(id)", "", theirs, row), old);
    refused(&gives("|n: Int| first(n)", &format!("let first = {of_the_state}"), theirs, row), old);
    refused(&gives(of_the_state, "", &format!("if v.days > 3 {{ {theirs} }}"), row), old);
    refused(&gives(of_the_state, "", "empty(id, v.owner)", row), old);
    // Whatever its answer decides, and whoever is given the function.
    refused(&gives(of_the_state, "", theirs, "if read(1) == \"ill\" { tickets[id].days <- 1 }"), old);
    // One made after the write reads what is there, and is held to it.
    refused(&gives(of_the_state, theirs, "", row), "note is written as personal data of caller");
    // One called before it, one that a field was written since, and one that reads no one's value.
    passes(&gives(of_the_state, "", "", row));
    passes(&gives(of_the_state, "", "let was = read(1)", "tickets[id].note <- was"));
    passes(&gives(of_the_state, "", "tickets[id].days <- 3", "tickets[id].note <- read(1)"));
    passes(&gives(
        "|n: Int| if tickets[id] is some(row) { row.days + n } else { n }",
        "",
        theirs,
        "tickets[id].days <- read(1)",
    ));
}

// A program checked in the time of one its size: twice as many ways to a note are no more notes.
fn soon(program: &str, why: Option<&str>) {
    let since = Instant::now();
    match why {
        Some(why) => refused(program, why),
        None => passes(program),
    }
    let took = since.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
}

#[test]
fn what_a_pure_gives_is_read_once_however_many_call_it() {
    // Each calls the one before six times, as far as it is deep.
    let calls = |deep: usize| {
        let mut out = String::from("pure said0(t: Ticket) -> Text { t.note }\n");
        for at in 1..=deep {
            let one = format!("said{}(t)", at - 1);
            let six = [one.as_str(); 6].join(" + ");
            writeln!(out, "pure said{at}(t: Ticket) -> Text {{ {six} }}").expect("a text takes more");
        }
        out
    };
    let deep = calls(30);
    soon(&into_own(&deep, "said30(own)"), None);
    soon(
        &into_own(&deep, "tickets.fold(\"\", |all, t| said30(t))"),
        Some("note is written as personal data of tickets[id].owner, and is made from that of t.owner"),
    );
    // Ten that each call all of them.
    let mut round = String::new();
    for at in 0..10 {
        let all = (0..10).map(|to| format!("part{to}(t, n - 1)")).collect::<Vec<_>>().join(" + ");
        writeln!(round, "pure part{at}(t: Ticket, n: Int) -> Text {{ if n == 0 {{ t.note }} else {{ {all} }} }}")
            .expect("a text takes more");
    }
    soon(&into_own(&round, "part0(own, 2)"), None);
    // Functions inside functions, each of which may give the note.
    let mut inner = String::from("t.note.length()");
    for at in 0..12 {
        inner = format!(
            "let of{at} = |n{at}: Int| {{
    if n{at} == 3 {{ return t.note.length() }}
    {inner}
  }}
  of{at}(1)"
        );
    }
    let functions = format!("pure long(t: Ticket) -> Int {{\n  {inner}\n}}");
    soon(&into_own(&functions, "\"{long(own)}\""), None);
    soon(&into_open(&functions, "if tickets[id] is some(t) { long(t) } else { 0 }"), Some(NEEDS));
}

#[test]
fn a_pure_that_goes_down_a_tree_reads_the_notes_of_people_it_does_not_know() {
    let walks = "record Node { id: Id, owner: Id, personal note of owner: Text, a: Option[Node], b: Option[Node], c: Option[Node], d: Option[Node] }
shared nodes: List[Node] = []
pure all(n: Node) -> Text { n.note + under(n.a) + under(n.b) + under(n.c) + under(n.d) }
pure under(n: Option[Node]) -> Text { if n is some(i) { all(i) } else { \"\" } }
effect gather(id: Id) {
  allow caller == operator
  if nodes[id] is some(n) { nodes[id].note <- all(n) }
}";
    soon(
        walks,
        Some("note is written as personal data of nodes[id].owner, and is made from that of people who are not"),
    );
}
