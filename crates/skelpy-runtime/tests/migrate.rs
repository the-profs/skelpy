//! A log written by one version of a program, opened by the next: each row brought through the steps of `migrate`, the
//! first held to the fields it says it reads, and a log that a step cannot read refused, with why.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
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
    assert!(why.contains("write migrate Order 1 -> 2 (id: Id, price: Int) { Order { ... } }"), "{why}");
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
}

shared orders: List[Order] = []

effect place(price: Int) {
  allow anyone
  let line = Line { id: caller, price: price }
  orders[caller] <- Order { id: caller, lines: [line, line], best: some(line), named: ["a": (1, line)] }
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
}

migrate Line 1 -> 2 (id: Id, price: Int) {
  Line { id: id, cents: price * 100 }
}

migrate Line 2 -> 3 {
  Line { id: id, total: cents eur, count: 1 }
}

migrate Order 1 -> 2 (id: Id, lines: List[Line], best: Option[Line], named: Map[Text, (Int, Line)]) {
  Order { id: id, lines: append(lines, Line { id: id, total: sum(lines, 0 eur) { l in l.total }, count: 2 }), best: best, named: named }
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
    let whole = |best: &str| format!("{{ best: {best}, id: me, lines: {lines}, named: [a: (1, {line})] }}");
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

// Whether the bytes of a text are anywhere in the files of a folder.
fn on_disk(dir: &Path, text: &str) -> bool {
    std::fs::read_dir(dir).expect("a folder").flatten().any(|entry| {
        let path = entry.path();
        if path.is_dir() {
            on_disk(&path, text)
        } else {
            let bytes = std::fs::read(&path).unwrap_or_default();
            bytes.windows(text.len()).any(|window| window == text.as_bytes())
        }
    })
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
