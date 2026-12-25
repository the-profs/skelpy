//! What a program says and what it means are one thing: a name that would hide another, a list named where nothing is,
//! two values that are both missing, a row held twice, and an import that works without being named, each refused with
//! what to write, or taken for what it is.

use skelpy_core::check::program::Program;
use skelpy_core::errors::CompileError;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames};
use skelpy_core::package::read::resolve_program;
use skelpy_core::package::{Failure, MapTree};

fn files(texts: &[(&str, &str)]) -> Result<Program, CompileError> {
    let manifest = ("sky.json", r#"{ "name": "s", "version": "0.1.0", "main": "s.sky" }"#);
    let files = [manifest].iter().chain(texts).map(|(path, text)| (path.to_string(), text.to_string())).collect();
    let tree = MapTree { files, ..MapTree::default() };
    let (entry, text) = texts[0];
    resolve_program(text, &tree, entry, true).0.map_err(|failure| match failure {
        Failure::Mistake(err) => err,
        Failure::Said(why) => panic!("{why}"),
    })
}

// Each mistake of a program, `file:line: what`, and what it says to do.
fn said(texts: &[(&str, &str)]) -> Vec<(String, String)> {
    let Err(err) = files(texts) else { return Vec::new() };
    let all = if err.all.is_empty() { vec![err] } else { err.all };
    let shown = |one: CompileError| {
        let place = format!("{}:{}", one.span.file().unwrap_or(texts[0].0), one.span.line);
        (format!("{place}: {}", one.reason), one.help.unwrap_or_default())
    };
    all.into_iter().map(shown).collect()
}

#[track_caller]
fn refused(text: &str, says: &str, help: &str) {
    assert_eq!(said(&[("s.sky", text)]), [(format!("s.sky:{says}"), help.to_string())], "{text}");
}

#[track_caller]
fn compiles(texts: &[(&str, &str)]) {
    assert_eq!(said(texts), [], "{texts:?}");
}

// What a pure of a program gives, as a program writes it.
fn gives(text: &str, pure: &str) -> String {
    let prog = files(&[("s.sky", text)]).unwrap_or_else(|err| panic!("{}: {text}", err.reason));
    let code = Code::new(&prog);
    let func = code.pure(pure).expect("a pure");
    Machine::new().run(&code, func, [], &mut NoHooks, &NoNames).expect("it runs").show()
}

const ROWS: &str = "record Job { id: Id, owner: Id, title: Text, done: Option[Time] }
shared jobs: List[Job] = []
view Card(Job) { allow anyone  id  title }
";

#[test]
fn a_parameter_of_a_flow_does_not_take_the_name_of_a_field_of_its_rows() {
    refused(
        &format!("{ROWS}flow named(jobs, title: Text) as Card where title == title"),
        "4: title is a field of the rows, and a parameter of that name would hide it",
        "use another name for the parameter: where title == wanted",
    );
    compiles(&[("s.sky", &format!("{ROWS}flow named(jobs, wanted: Text) as Card where title == wanted"))]);
}

#[test]
fn two_values_that_may_be_missing_are_not_taken_for_equal() {
    let same = |test: &str| format!("{ROWS}pure same(a: Job, b: Job) -> Bool {{ {test} }}");
    let tested = "4: an Option is tested with `is some` or `is none`, or named with `is some(found)`";
    refused(&same("a.done == b.done"), tested, "name one of them first: if a.done is some(found)");
    refused(&same("a.done == none"), tested, "a.done is none");
    refused(&same("none != a.done"), tested, "a.done is some");
    let found = "pure same(a: Id, b: Id) -> Bool { jobs[a].owner == b }";
    refused(&format!("{ROWS}{found}"), tested, "jobs[a].owner == some(b), or name it first with is some(found)");
    for held in [
        "pure same(a: Id, b: Id) -> Bool { jobs[a].owner == some(b) }",
        "pure p(a: Option[Int]) -> Bool { a != some(1) }",
    ] {
        compiles(&[("s.sky", &format!("{ROWS}{held}"))]);
    }
    let pures = "pure one(a: Option[Int]) -> Bool { a == some(1) }
pure all() -> List[Bool] { [one(some(1)), one(some(2)), one(none)] }";
    assert_eq!(gives(pures, "all"), "[true, false, false]");
    // An assertion says what both are.
    compiles(&[("s.sky", &format!("{ROWS}test \"none yet\" {{ expect jobs[caller] == none }}"))]);
}

#[test]
fn a_list_that_is_not_shared_is_read_by_a_position() {
    let pure = |lines: &str| {
        format!("record Part {{ name: Text, n: Int }}\npure second(parts: List[Part]) -> Text {{ {lines} }}")
    };
    compiles(&[("s.sky", &pure("if parts[1] is some(part) { part.name } else { \"\" }"))]);
    let all = "pure all() -> Text { second([Part { name: \"a\", n: 1 }, Part { name: \"b\", n: 2 }]) }";
    assert_eq!(gives(&format!("{}\n{all}", pure("if parts[1] is some(part) { part.name } else { \"\" }")), "all"), "b");
    refused(
        "record Part { name: Text }\npure p(parts: List[Part], at: Id) -> Bool { parts[at] is some }",
        "2: Part has no id, and a list of it is not read by one",
        "read it by a position, an Int, or give Part an id: Id",
    );
    // A shared one is not: a position moves when someone else writes the list.
    let shared = format!("{ROWS}effect f() {{ allow anyone  if jobs[0] is some(_) {{ reject \"no\" }} }}");
    assert_eq!(said(&[("s.sky", &shared)]).len(), 1);
}

#[test]
fn a_let_may_say_its_kind() {
    compiles(&[("s.sky", "pure f(n: Int) -> Int { let half: Int = n / 2  half }")]);
    assert_eq!(gives("pure f() -> Text { let none_yet: Option[Text] = none  none_yet.default(\"tea\") }", "f"), "tea");
    refused("pure f(n: Int) -> Int {\n  let half: Text = n\n  n + half.length()\n}", "2: half is Text, found Int", "");
}

const TRANSFER: &str = "record Account { id: Id, held: Int }
shared accounts: List[Account] = []
";

#[test]
fn an_effect_writes_two_rows_of_a_list_that_it_holds_whole() {
    let lines = "  allow anyone
  if accounts[from] is some(one) and accounts[to] is some(other) {
    accounts[from].held <- one.held - 5
    accounts[to].held <- other.held + 5
  }
}";
    refused(
        &format!("{TRANSFER}effect move(from: Id, to: Id) {{\n{lines}"),
        "3: effect move touches accounts[from] and accounts[to]",
        "write the second row in a message, with after, or hold its collection whole, effect move(...) locks accounts, so that calls take turns",
    );
    compiles(&[("s.sky", &format!("{TRANSFER}effect move(from: Id, to: Id) locks accounts {{\n{lines}"))]);
}

#[test]
fn a_row_that_a_pure_finds_by_what_it_is_given_is_a_row_of_the_effect() {
    let pures = "pure held(of: Id) -> Int { if accounts[of] is some(one) { one.held } else { 0 } }
pure most() -> Int { fold(accounts, 0) { top, one in max(top, one.held) } }
";
    let effect = |of: &str| {
        format!(
            "{TRANSFER}{pures}effect add(id: Id, other: Id) {{\n  allow anyone\n  accounts[id].held <- {of} + 1\n}}"
        )
    };
    compiles(&[("s.sky", &effect("held(id)"))]);
    let two = "touches accounts[id] and accounts[other]";
    let found = said(&[("s.sky", &effect("held(other)"))]);
    assert!(found.len() == 1 && found[0].0.ends_with(two), "{found:?}");
    let found = said(&[("s.sky", &effect("held(caller)"))]);
    assert!(found.len() == 1 && found[0].0.ends_with("touches accounts[caller] and accounts[id]"), "{found:?}");
    let found = said(&[("s.sky", &effect("most()"))]);
    assert_eq!(found, [("s.sky:7: effect add must lock accounts".into(), "effect add(...) locks accounts".into())]);
}

#[test]
fn a_row_found_by_what_nothing_names_is_a_mistake_of_the_name() {
    // The list would not be held for a name that is mistyped, nor would holding it mend the name.
    refused(
        &format!("{TRANSFER}effect add(id: Id) {{\n  allow anyone\n  accounts[di].held <- 5\n}}"),
        "5: unknown name di",
        "did you mean `id`?",
    );
    let made = "effect open() {\n  allow anyone\n  let id = new_id()\n  accounts[id] <- Account { id: id, held: 0 }\n}";
    refused(&format!("{TRANSFER}{made}"), "5: unknown pure new_id", "");
}

#[test]
fn each_list_that_an_effect_is_to_hold_whole_is_told() {
    let two = format!(
        "{TRANSFER}shared cards: List[Account] = []\nshared most: Int = 0\neffect count_all() {{\n  allow anyone\n  most <- accounts.length() + cards.length()\n}}\neffect count_cards() {{\n  allow anyone\n  most <- cards.length()\n}}"
    );
    let both = "effect count_all(...) locks accounts locks cards";
    let told = [
        ("s.sky:7: effect count_all must lock accounts", both),
        ("s.sky:7: effect count_all must lock cards", both),
        ("s.sky:11: effect count_cards must lock cards", "effect count_cards(...) locks cards"),
    ];
    assert_eq!(said(&[("s.sky", &two)]), told.map(|(says, help)| (says.to_string(), help.to_string())));
}

#[test]
fn what_an_effect_holds_and_a_flow_reads_is_there() {
    refused(
        &format!("{TRANSFER}effect add() locks acounts {{ allow anyone }}"),
        "3: unknown shared acounts",
        "did you mean `accounts`?",
    );
    refused(
        "record A { id: Id }\nview Card(A) { allow anyone  id }\nflow all(rows) as Card",
        "3: unknown shared rows",
        "",
    );
}

const SEATS: &str = "export record Seat { id: Id, taken: Bool }
export shared seats: List[Seat] = []
export effect take(id: Id) { allow anyone  if seats[id] is some(_) { seats[id].taken <- true } }
export pure free(n: Int) -> Int { n - 1 }
";

#[test]
fn an_import_of_a_file_that_works_without_being_named_is_used() {
    compiles(&[("s.sky", "import seats"), ("seats.sky", SEATS)]);
    let nothing = "s.sky:1: nothing in this file uses".to_string();
    assert_eq!(
        said(&[("s.sky", "import seats { free }"), ("seats.sky", SEATS)]),
        [(
            format!("{nothing} what it imports from seats"),
            "remove its names, import seats, or all of it when another file imports seats".to_string()
        )]
    );
    // One that only gives names does nothing unless one is used, and goes by the edit.
    let err = files(&[("s.sky", "import sums"), ("sums.sky", "export pure free(n: Int) -> Int { n - 1 }")])
        .expect_err("an import of nothing");
    assert_eq!((err.reason.as_str(), err.replace.len()), ("nothing in this file uses sums", 1));
}

#[test]
fn a_file_does_not_import_itself() {
    let help = "remove the import".to_string();
    let own = "this file is seats itself, and has its names without an import";
    let texts = [("s.sky", "import seats"), ("seats.sky", &format!("import seats\n{SEATS}"))];
    assert_eq!(said(&texts), [(format!("seats.sky:1: {own}"), help.clone())]);
    let test = "import seats\ntest \"one is free\" { expect free(2) == 1 }";
    let part = "this file is part of seats, and has its names without an import";
    let texts = [("s.sky", "import seats"), ("seats.sky", SEATS), ("seats.test.sky", test)];
    assert_eq!(said(&texts), [(format!("seats.test.sky:1: {part}"), help.clone())]);
    let texts = [("s.sky", SEATS), ("s.test.sky", "import s\ntest \"one is free\" { expect free(2) == 1 }")];
    assert_eq!(
        said(&texts),
        [("s.test.sky:1: this file is part of s, and has its names without an import".into(), help)]
    );
}

#[test]
fn a_file_that_names_a_module_it_does_not_import_is_told_to() {
    let help = "seats is a module, which this file reaches when it imports it: import seats".to_string();
    let named = "import seats { free }\npure two() -> Int { free(seats.free(4)) }";
    let found = said(&[("s.sky", named), ("seats.sky", SEATS)]);
    assert_eq!(found, [("s.sky:2: unknown name seats".to_string(), help.clone())]);
    let test = "import seats { free }\ntest \"it is taken\" {\n  expect free(1) == 0\n  seats.take(caller)\n}";
    assert_eq!(said(&[("s.sky", test), ("seats.sky", SEATS)]), [("s.sky:4: unknown name seats".to_string(), help)]);
}

#[test]
fn a_module_does_not_read_a_name_of_the_entry_for_its_own() {
    // `lines` is a list of the program's file, which the module does not see: its parameter is no such list.
    let module = "export pure total(lines: List[Int]) -> Int { sum(lines) { n in n } }
export pure first(lines: Id) -> Id { let owner = lines  owner }
";
    let entry = "import sums
record Line { id: Id, n: Int }
shared lines: List[Line] = []
shared owner = 0
shared all = 0
effect add(n: Int) { allow anyone  all <- sums.total([n, all]) }
effect of(id: Id) -> Id { allow anyone  sums.first(id) }
";
    compiles(&[("s.sky", entry), ("sums.sky", module)]);
}

#[test]
fn a_relation_is_used_from_another_file() {
    let teams = "export record Team { id: Id, name: Text }
export shared all: List[Team] = []
export record Member { id: Id, person: Id, team: Id }
export shared members: List[Member] = []
export relation belongs of Team in members by team
";
    let entry = "import teams
shared note = \"\"
effect write(team: Id) locks teams.members { allow caller in team.belongs  note <- \"x\" }
";
    let found = said(&[("s.sky", entry), ("teams.sky", teams)]);
    assert_eq!(found, [], "{found:?}");
}

#[test]
fn a_pure_that_finds_the_root_of_a_domain_reads_the_row_it_is_given() {
    let program = |called: &str| {
        format!(
            "record Order {{ id: Id, total: Int }}
record Line of Order {{ id: Id, price: Int }}
shared orders: List[Order] = []
shared lines: List[Line] = []
pure owed(order: Id) -> Int {{ if orders[order] is some(one) {{ one.total }} else {{ 0 }} }}
effect add(order: Id, other: Id) locks orders[order] {{
  allow anyone
  let id = Id.new()
  lines[id] <- Line {{ id: id, price: owed({called}) }}
}}"
        )
    };
    compiles(&[("s.sky", &program("order"))]);
    refused(
        &program("other"),
        "9: effect add works in the domain of orders[order], and reads no other row of orders",
        "orders[order]",
    );
}
