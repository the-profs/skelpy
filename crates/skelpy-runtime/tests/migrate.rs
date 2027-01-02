//! A log written by one version of a program, opened by the next: each row brought through the steps of `migrate`, the
//! first held to the fields it says it reads, and a log that a step cannot read refused, with why.

#[path = "common/files.rs"]
mod files;

use files::on_disk;
use skelpy_core::check::program::Program;
use skelpy_core::package::MapTree;
use skelpy_core::package::read::resolve_program;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

const FIRST: &str = "record Order {\n  id: Id\n  price: Int\n}\n\nshared orders: List[Order] = []\n\neffect place(price: Int) {\n  allow anyone\n  orders[caller] <- Order { id: caller, price: price }\n}\n";

// A log of the first version, with anna's order of 5, in a folder of its own.
fn written(name: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("migrate-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let mut world = World::open(&compiled(FIRST), &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call("place", "anna", vec![Value::Int(5)], None).ok());
    path
}

fn opened(text: &str, path: &Path) -> Result<World, Vec<String>> {
    World::open(&compiled(text), path, Ids::Seeded(3))
}

fn one_order(world: &World) -> Value {
    let orders = world.read("orders").expect("orders");
    orders.items().first().cloned().expect("one order")
}

#[test]
fn a_row_goes_through_each_step_with_the_fields_the_first_says_it_reads() {
    let path = written("steps");
    let next = "enum State { Open Paid }\n\nrecord Order {\n  id: Id\n  total: Money[eur]\n  state: State\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Int) {\n  Order { id: id, cents: price * 100 }\n}\n\nmigrate Order 2 -> 3 {\n  Order { id: id, total: cents eur, state: Open }\n}\n\nshared orders: List[Order] = []\n";
    let world = opened(next, &path).expect("the log opens");
    let order = one_order(&world);
    assert_eq!(order.field("total").map(Value::show).as_deref(), Some("EUR 5.00"), "a price of 5 is 500 cents");
    assert_eq!(order.field("state"), Some(&Value::Tag("Open".into())), "a tag in a step is the tag");
    assert!(order.field("price").is_none() && order.field("cents").is_none(), "{}", order.show());
}

#[test]
fn a_step_that_says_only_what_changed_brings_the_rows_that_one_with_every_field_does() {
    const SHARED: &str = "\n\nshared orders: List[Order] = []\n\neffect place(price: Int) {\n  allow anyone\n  orders[caller] <- Order { id: caller, total: price eur, state: Open }\n}\n";
    const ORDER: &str =
        "enum State { Open Paid }\n\nrecord Order {\n  id: Id\n  total: Money[eur]\n  state: State\n}\n\n";
    let path = written("changed");
    let short = format!(
        "{ORDER}migrate Order 1 -> 2 (price: Int) {{ state: Paid }}\nmigrate Order 2 -> 3 {{ total: price eur }}{SHARED}"
    );
    let long = format!(
        "{ORDER}migrate Order 1 -> 2 (id: Id, price: Int) {{\n  Order {{ id: id, price: price, state: Paid }}\n}}\n\nmigrate Order 2 -> 3 {{\n  Order {{ id: id, total: price eur, state: state }}\n}}{SHARED}"
    );
    // Each opens the log that the other wrote in.
    for (text, caller, rows) in [(&short, "bea", 2), (&long, "carl", 3), (&short, "dora", 4)] {
        let mut world = opened(text, &path).expect("the log opens");
        world.logs.echo = false;
        assert_eq!(one_order(&world).field("state"), Some(&Value::Tag("Paid".into())));
        assert_eq!(one_order(&world).field("total").map(Value::show).as_deref(), Some("EUR 0.05"));
        world.session(caller, None);
        assert!(world.call("place", caller, vec![Value::Int(7)], None).ok());
        assert_eq!(world.read("orders").expect("orders").items().len(), rows);
    }
    // One that says something else of the rows is not the step that made them.
    let other = short.replace("state: Paid }", "state: Open }");
    let why = opened(&other, &path).err().expect("refused").join("\n");
    assert!(
        why.contains("migrate Order 1 -> 2 is not the one that made the rows of the log; put it back as it was"),
        "{why}"
    );
}

#[test]
fn a_step_that_reads_a_field_as_another_kind_than_the_log_holds_is_refused_when_the_log_opens() {
    let path = written("kind");
    let next = "record Order {\n  id: Id\n  label: Text\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Text) {\n  Order { id: id, label: price }\n}\n\nshared orders: List[Order] = []\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(
        why.contains("migrate Order 1 -> 2 reads price: Text, and the log holds Order at version 1, where its rows hold price: Int"),
        "{why}"
    );
    let next = "record Order {\n  id: Id\n  label: Text\n}\n\nmigrate Order 1 -> 2 (id: Id, title: Text) {\n  Order { id: id, label: title }\n}\n\nshared orders: List[Order] = []\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(why.contains("where its rows have no title"), "{why}");
}

#[test]
fn a_record_changed_without_a_step_is_told_the_step_with_what_the_log_holds() {
    let path = written("missing");
    let next = "record Order {\n  id: Id\n  total: Money[eur]\n}\n\nshared orders: List[Order] = []\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(why.contains("write migrate Order 1 -> 2 (price: Int) { total: ... }"), "{why}");
}

#[test]
fn a_step_that_stops_on_a_row_refuses_the_log() {
    let path = written("stops");
    let next = "record Order {\n  id: Id\n  share: Int\n}\n\nmigrate Order 1 -> 2 (id: Id, price: Int) {\n  Order { id: id, share: price / 0 }\n}\n\nshared orders: List[Order] = []\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(why.contains("migrate Order 1 -> 2 stops on a row of Order: "), "{why}");
}

const NESTED: &str = r#"record Line {
  id: Id
  price: Int
}

record Order {
  id: Id
  lines: List[Line]
  best: Option[Line]
  named: Map[Text, (Int, Line)]
  paid: Paid
}

enum Paid { Cash, Card(Line, Int) }

shared orders: List[Order] = []

effect place(price: Int) {
  allow anyone
  let line = Line { id: caller, price: price }
  orders[caller] <- Order { id: caller, lines: [line, line], best: some(line), named: ["a": (1, line)], paid: Card(line, 7) }
}
"#;

// The lines go through two steps and the order through one, which reads its lines and makes one of its own.
const NESTED_NEXT: &str = r"record Line {
  id: Id
  total: Money[eur]
  count: Int
}

record Order {
  id: Id
  lines: List[Line]
  best: Option[Line]
  named: Map[Text, (Int, Line)]
  paid: Paid
}

enum Paid { Cash, Card(Line, Int) }

migrate Line 1 -> 2 (id: Id, price: Int) {
  Line { id: id, cents: price * 100 }
}

migrate Line 2 -> 3 {
  Line { id: id, total: cents eur, count: 1 }
}

migrate Order 1 -> 2 (id: Id, lines: List[Line], best: Option[Line], named: Map[Text, (Int, Line)], paid: Paid) {
  Order { id: id, lines: lines + [Line { id: id, total: lines.sum(|l| l.total), count: 2 }], best: best, named: named, paid: paid }
}

shared orders: List[Order] = []

effect touch(id: Id) {
  allow anyone
  if orders[id] is some(order) { orders[id].best <- none }
}
";

#[test]
fn a_record_inside_a_row_goes_through_its_steps_before_the_row_goes_through_its_own() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("migrate-nested");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let mut world = World::open(&compiled(NESTED), &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call("place", "anna", vec![Value::Int(5)], None).ok());
    drop(world);
    let said = |world: &World| {
        let order = one_order(world);
        let ids = order.field("id").expect("an id").show();
        order.show().replace(&ids, "me")
    };
    let line = "{ count: 1, id: me, total: EUR 5.00 }";
    let lines = format!("[{line}, {line}, {{ count: 2, id: me, total: EUR 10.00 }}]");
    let whole = |best: &str| {
        format!("{{ best: {best}, id: me, lines: {lines}, named: [a: (1, {line})], paid: Card({line}, 7) }}")
    };
    let mut world = opened(NESTED_NEXT, &path).expect("the log opens");
    world.logs.echo = false;
    assert_eq!(said(&world), whole(&format!("some({line})")));
    world.checkpoint_every(1);
    let id = one_order(&world).field("id").cloned().expect("an id");
    assert!(world.call("touch", "anna", vec![id], None).ok());
    assert_eq!(said(&world), whole("none"));
    drop(world);
    // From the checkpoint, whose rows are at their versions now, and from the events, read from the start.
    assert_eq!(said(&opened(NESTED_NEXT, &path).expect("the log opens")), whole("none"));
    for checkpoint in std::fs::read_dir(path.join("checkpoints")).expect("the checkpoints") {
        std::fs::remove_file(checkpoint.expect("one").path()).expect("it is taken away");
    }
    assert_eq!(said(&opened(NESTED_NEXT, &path).expect("the log opens")), whole("none"));
}

const PEOPLE: &str = "record Person {\n  id: Id\n  personal nick of id: Text keep 30.days\n  visits: Int\n}\n\nshared people: List[Person] = []\n\neffect join(personal nick of caller: Text) {\n  allow anyone\n  people[caller] <- Person { id: caller, nick: nick, visits: 1 }\n}\n";

// The same people two versions on: the nick was moved to `alias`, whose person `who` says, and is read by no step as
// anyone's but theirs.
fn people_later(reads: &str) -> String {
    format!(
        "record Person {{\n  who: Id\n  id: Id\n  personal alias of who: Text keep 30.days\n  visits: Int\n}}\n\nmigrate Person 1 -> 2 ({reads}) {{\n  Person {{ id: id, shown: nick.trim(), visits: visits + 1 }}\n}}\n\nmigrate Person 2 -> 3 {{\n  Person {{ who: id, id: id, alias: shown, visits: visits + 1 }}\n}}\n\nshared people: List[Person] = []\n\neffect visit() {{\n  allow anyone\n  people[caller].visits <- 9\n}}\n"
    )
}

fn joined(name: &str) -> PathBuf {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("migrate-{name}"));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let mut world = World::open(&compiled(PEOPLE), &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call("join", "anna", vec![Value::text("starling")], None).ok());
    path
}

#[test]
fn a_value_of_a_persons_is_still_theirs_past_the_steps_of_a_migration() {
    let path = joined("theirs");
    let next = people_later("id: Id, personal nick of id: Text, visits: Int");
    let until = |world: &World| {
        let row = world.read("people").expect("people").items().first().cloned().expect("a row");
        let Some(Value::Personal(theirs)) = row.field("alias").cloned() else { panic!("{}", row.show()) };
        assert_eq!((&theirs.value, Some(&theirs.subject)), (&Value::text("starling"), row.field("who")));
        theirs.until
    };
    let world = World::open(&compiled(PEOPLE), &path, Ids::Seeded(3)).expect("it opens");
    let Value::List(rows) = world.read("people").expect("people") else { panic!("a list") };
    let Some(Value::Personal(before)) = rows.first().and_then(|row| row.field("nick")).cloned() else { panic!() };
    drop(world);
    let mut world = opened(&next, &path).expect("the log opens");
    world.logs.echo = false;
    // Kept until the day it was kept until, and no longer.
    assert!(before.until.is_some());
    assert_eq!(until(&world), before.until);
    let id = one_person(&world);
    world.session("anna", Some(id.clone()));
    assert!(world.call("visit", "anna", Vec::new(), None).ok());
    let operator = world.operator_call("forget", vec![id], None, None, None);
    assert!(operator.ok(), "{operator:?}");
    let row = world.read("people").expect("people").items().first().cloned().expect("a row");
    assert_eq!(row.field("alias"), Some(&Value::Forgotten));
    drop(world);
    assert!(!on_disk(path.parent().expect("a folder"), "starling"));
}

#[test]
fn a_value_of_a_persons_that_a_step_leaves_as_it_was_is_still_theirs() {
    let path = joined("left");
    let held = |world: &World| {
        let row = world.read("people").expect("people").items().first().cloned().expect("a row");
        (row.field("nick").cloned().expect("a nick"), row.field("id").cloned().expect("an id"))
    };
    let world = World::open(&compiled(PEOPLE), &path, Ids::Seeded(3)).expect("it opens");
    let before = held(&world);
    drop(world);
    let next = PEOPLE
        .replace(
            "  visits: Int\n}\n",
            "  visits: Int\n  level: Int\n}\n\nmigrate Person 1 -> 2 { level: visits + 1 }\n",
        )
        .replace("visits: 1 }", "visits: 1, level: 1 }");
    let mut world = opened(&next, &path).expect("the log opens");
    world.logs.echo = false;
    assert_eq!(held(&world), before);
    let Value::Personal(theirs) = &before.0 else { panic!("a value of anna's") };
    assert_eq!((&theirs.value, &theirs.subject, theirs.until.is_some()), (&Value::text("starling"), &before.1, true));
    let operator = world.operator_call("forget", vec![before.1.clone()], None, None, None);
    assert!(operator.ok(), "{operator:?}");
    assert_eq!(held(&world).0, Value::Forgotten);
    drop(world);
    assert!(!on_disk(path.parent().expect("a folder"), "starling"));
}

fn one_person(world: &World) -> Value {
    let people = world.read("people").expect("people");
    people.items().first().and_then(|row| row.field("who")).cloned().expect("whose it is")
}

#[test]
fn a_step_says_that_it_reads_a_value_of_a_persons_and_gives_it_to_no_one_else() {
    let path = joined("unsaid");
    let why = opened(&people_later("id: Id, nick: Text, visits: Int"), &path).err().expect("refused").join("\n");
    assert!(
        why.contains("migrate Person 1 -> 2 reads nick as no one's, and the log holds it as a person's: the first step says whose it is, personal nick of ...: Text"),
        "{why}"
    );
    let compile = |text: &str| {
        let source = skelpy_core::syntax::lexer::read_source(text);
        let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
        match skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0 {
            Ok(_) => String::new(),
            Err(skelpy_core::package::Failure::Mistake(err)) => err.reason,
            Err(skelpy_core::package::Failure::Said(why)) => why,
        }
    };
    let record = "record Note {\n  id: Id\n  author: Id\n  label: Text\n  personal body of author: Text\n}\n\nshared notes: List[Note] = []\n\n";
    let step = |body: &str| {
        compile(&format!(
            "{record}migrate Note 1 -> 2 (id: Id, author: Id, personal body of author: Text) {{\n  {body}\n}}\n"
        ))
    };
    assert_eq!(step("Note { id: id, author: author, label: \"\", body: body }"), "");
    assert_eq!(
        step("Note { id: id, author: author, label: body, body: body }"),
        "a personal value needs a personal field"
    );
    assert_eq!(
        step("Note { id: id, author: author, label: if body == \"\" { \"none\" } else { \"some\" }, body: body }"),
        "a personal value needs a personal field"
    );
    assert!(step("Note { id: id, author: id, label: \"\", body: body }").contains("is made from that of author"));
    // A step before the last keeps the field that says whose it is.
    let two = compile(&format!(
        "{record}migrate Note 1 -> 2 (id: Id, author: Id, personal body of author: Text) {{\n  Note {{ id: id, body: body }}\n}}\n\nmigrate Note 2 -> 3 {{\n  Note {{ id: id, author: id, label: \"\", body: body }}\n}}\n"
    ));
    assert_eq!(two, "body is personal data, and Note at version 2 does not say whose");
}

const STARTS: &str = "shared prices: Map[Text, Int] = [\"tea\": 1, \"rum\": 2]\nshared open: Set[Text] = Set.of([\"mon\"])\nshared count: Int = 0\n\neffect price(name: Text, to: Int) {\n  allow anyone\n  prices[name] <- to\n  open <- open.with(name)\n}\n";

#[test]
fn what_the_log_holds_does_not_change_with_the_start_a_program_gives_a_name() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("migrate-starts");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let mut world = World::open(&compiled(STARTS), &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    for (name, to) in [("gin", 3), ("tea", 4)] {
        assert!(world.call("price", "anna", vec![Value::text(name), Value::Int(to)], None).ok());
    }
    let held = |world: &World| (world.read("prices").expect("prices").show(), world.read("open").expect("open").show());
    let before = held(&world);
    drop(world);
    let next = STARTS.replace("[\"tea\": 1, \"rum\": 2]", "[\"ale\": 7]").replace("Set.of([\"mon\"])", "[]");
    let next = next.replace("shared open: Set[Text] = []", "shared open: Set[Text] = Set.of([\"tue\"])");
    assert_eq!(held(&opened(&next, &path).expect("it opens")), before);
    // Another kind under the name is told what the log holds.
    let next = "shared prices: Int = 0\nshared open: Set[Text] = Set.of([\"mon\"])\nshared count: Int = 0\n";
    let why = opened(next, &path).err().expect("refused").join("\n");
    assert!(why.contains("the log holds prices as it was before its kind changed"), "{why}");
}

// The program whose entry says these lines, with the enum and the row it is kept in in a file of their own.
fn of_modules(entry: &str, module: &str, text: &str) -> Arc<Program> {
    let manifest = ("sky.json".to_string(), r#"{ "name": "s", "version": "0.1.0", "main": "app.sky" }"#.to_string());
    let files = [manifest, (format!("{module}.sky"), text.to_string())].into_iter().collect();
    let tree = MapTree { files, ..MapTree::default() };
    Arc::new(resolve_program(entry, &tree, "app.sky", false).0.unwrap_or_else(|why| panic!("{why:?}")))
}

#[test]
fn a_tag_that_holds_values_is_read_under_the_name_its_enum_has_now() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("migrate-tags");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let plan = |module: &str| {
        format!(
            "record Plan {{ id: Id, shapes: List[{module}.Shape], by: Map[{module}.Shape, Int] }}\nshared plans: List[Plan] = []\n"
        )
    };
    let first = format!(
        "import draw\n{}effect add(n: Int) {{\n  allow anyone\n  plans[caller] <- Plan {{ id: caller, shapes: [draw.Dot, draw.Rect(n, draw.Dot), draw.Rect(n, draw.Rect(1, draw.Dot))], by: [draw.Rect(n, draw.Dot): 1] }}\n}}\n",
        plan("draw")
    );
    let first = of_modules(&first, "draw", "export enum Shape { Dot, Rect(Int, Shape) }\n");
    let mut world = World::open(&first, &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call("add", "anna", vec![Value::Int(5)], None).ok());
    drop(world);
    let next = format!(
        "import art\n{}effect found(id: Id, n: Int) -> (Int, Bool) {{\n  allow anyone\n  if plans[id] is some(plan) {{ (plan.by[art.Rect(n, art.Dot)].default(0), plan.shapes[2].default(art.Dot) == art.Rect(n, art.Rect(1, art.Dot))) }} else {{ (0, false) }}\n}}\n",
        plan("art")
    );
    let next = of_modules(&next, "art", "export enum Shape was draw.Shape { Dot, Rect(Int, Shape) }\n");
    let mut world = World::open(&next, &path, Ids::Seeded(3)).expect("the log opens");
    world.logs.echo = false;
    world.session("anna", None);
    let plans = world.read("plans").expect("the plans");
    let id = plans.items()[0].field("id").cloned().expect("an id");
    let Outcome::Done(found) = world.call("found", "anna", vec![id, Value::Int(5)], None) else { panic!("it is done") };
    assert_eq!(found.show(), "(1, true)");
}

const CRATES: &str = "record Crate {\n  size: Int\n  weight: Int\n}\n\nmigrate Crate 1 -> 2 (size: Int) { Crate { size: size, weight: 0 } }\n\nrecord Pallet {\n  top: Crate\n  rest: List[Crate]\n}\n\nshared last = Crate { size: 0, weight: 1 }\n\nshared stacked = Pallet { top: Crate { size: 0, weight: 1 }, rest: [] }\n\neffect keep(crate: Crate) {\n  allow anyone\n  last <- crate\n}\n\neffect stack(pallet: Pallet) {\n  allow anyone\n  stacked <- pallet\n}\n";

// A crate as a window sends it, which says what it likes of its record: another version, or none and no name.
fn crate_sent(size: i64, weight: i64, says: Option<i64>) -> Value {
    let fields = vec![("weight".into(), Value::Int(weight)), ("size".into(), Value::Int(size))];
    Value::Rec(skelpy_core::value::Rec::new(fields, says.map(|version| ("Crate".into(), version))))
}

// The name and the version a record says, and its weight.
fn crate_held(value: &Value) -> (Option<(String, i64)>, Option<Value>) {
    let Value::Rec(record) = value else { panic!("{} is no record", value.show()) };
    (record.ty().clone().map(|(name, version)| (name.to_string(), version)), record.get("weight").cloned())
}

// A window is not the server: a record it sends says whatever version it likes, and a window that was never told the
// versions says the first. Kept as it was sent, the log would hold a row of the record as it is now that says it is
// one of before the change, and the step would be applied to it again when the log is next opened: here, its weight
// lost. The server makes what it is sent the program's own before anything reads it.
#[test]
fn a_record_a_window_sends_is_kept_at_the_version_the_program_says() {
    let base = Path::new(env!("CARGO_TARGET_TMPDIR")).join("migrate-sent");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    let path = base.join("app.sky.log");
    let prog = compiled(CRATES);
    let now = Some(("Crate".to_string(), 2));
    let mut world = World::open(&prog, &path, Ids::Seeded(3)).expect("made");
    world.logs.echo = false;
    world.session("anna", None);
    // The version before, the one of now, one that never was, and none.
    for (weight, says) in [(5, Some(1)), (6, Some(2)), (7, Some(9)), (8, None)] {
        assert!(world.call("keep", "anna", vec![crate_sent(4, weight, says)], None).ok(), "{says:?}");
        let last = world.read("last").expect("a crate");
        assert_eq!(crate_held(last), (now.clone(), Some(Value::Int(weight))), "sent saying {says:?}");
        // It is the record the program itself makes: the same fields in the same order, of the same kind.
        assert_eq!(
            *last,
            Value::Rec(skelpy_core::value::Rec::sorted_as(
                vec![("size".into(), Value::Int(4)), ("weight".into(), Value::Int(weight))],
                Some(("Crate".into(), 2)),
            ))
        );
    }
    // And so is each record inside what it sends, however far in.
    let pallet = Value::Rec(skelpy_core::value::Rec::new(
        vec![
            ("top".into(), crate_sent(1, 11, Some(1))),
            ("rest".into(), Value::List(vec![crate_sent(2, 12, None), crate_sent(3, 13, Some(2))].into())),
        ],
        Some(("Pallet".into(), 1)),
    ));
    assert!(world.call("stack", "anna", vec![pallet], None).ok());
    let held = |world: &World| {
        let stacked = world.read("stacked").expect("a pallet").clone();
        let top = crate_held(stacked.field("top").expect("a top"));
        let rest: Vec<_> = stacked.field("rest").expect("the rest").items().iter().map(crate_held).collect();
        (top, rest)
    };
    let stacked = (
        (now.clone(), Some(Value::Int(11))),
        vec![(now.clone(), Some(Value::Int(12))), (now.clone(), Some(Value::Int(13)))],
    );
    assert_eq!(held(&world), stacked);
    // The log opened again holds what was kept: no step is applied to a row of now.
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(3)).expect("the log opens again");
    assert_eq!(crate_held(again.read("last").expect("a crate")), (now, Some(Value::Int(8))));
    assert_eq!(held(&again), stacked);
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}
