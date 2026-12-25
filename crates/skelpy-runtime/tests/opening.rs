//! What a log says of the program that wrote it, held by the program that opens it: a name stored and dropped, or whose
//! kind changed, is told and never read as empty, whether the events or a checkpoint hold it; the records it was written
//! with are said by its root before the first event of a new version is; the people of the devices, each a frame of its
//! own, come back; and a log written to by hand, a process for each call, takes its checkpoints and lets go of the ids
//! of old calls.

use skelpy_core::check::program::Program;
use skelpy_core::log::event::{record, set_field};
use skelpy_core::value::Value;
use skelpy_runtime::disk::{refuse, steps};
use skelpy_runtime::log::store::{Reading, Store, read_root};
use skelpy_runtime::world::serve::token_key;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

fn folder(what: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-opening-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

fn opened(text: &str, log: &Path) -> Result<World, String> {
    let mut world = World::open(&compiled(text), log, Ids::Seeded(4)).map_err(|why| why.join("\n"))?;
    world.logs.echo = false;
    Ok(world)
}

fn done(world: &mut World, effect: &str, args: Vec<Value>) {
    let outcome = world.call(effect, "anna", args, None);
    assert!(outcome.ok(), "{effect}: {outcome:?}");
}

const SHOP: &str = "enum State { Open, Paid }

record Client {
  id: Id
  name: Text
  state: State
}

shared clients: List[Client] = []
shared rate = 5
shared total = 0
shared never = 7
shared state: State = Open

effect add(name: Text) {
  allow anyone
  let id = Id.new()
  clients[id] <- Client { id: id, name: name, state: Paid }
}

effect rated(n: Int) {
  allow anyone
  rate <- n
}

effect count() {
  allow anyone
  total <- total + 1
}

effect pay() {
  allow anyone
  state <- Paid
}
";

#[test]
fn a_name_dropped_or_whose_kind_changed_is_told_with_a_checkpoint_and_without_one() {
    let base = folder("names");
    for checkpoint in [false, true] {
        let log = base.join(format!("{checkpoint}.log"));
        let mut world = opened(SHOP, &log).expect("made");
        world.checkpoint_every(if checkpoint { 1 } else { 1000 });
        done(&mut world, "add", vec![Value::text("anna")]);
        done(&mut world, "rated", vec![Value::Int(500)]);
        done(&mut world, "pay", Vec::new());
        for _ in 0..12 {
            done(&mut world, "count", Vec::new());
        }
        drop(world);
        let held = std::fs::read_dir(log.join("checkpoints")).expect("a folder").count();
        assert_eq!(held > 0, checkpoint);
        let refused = |changes: &[(&str, &str)], says: &[&str]| {
            let next = changes.iter().fold(SHOP.to_string(), |text, (from, to)| text.replace(from, to));
            let to = changes[0].1;
            for looked in [false, true] {
                let why = if looked {
                    World::reading(&compiled(&next), &log).err().map(|why| why.join("\n"))
                } else {
                    opened(&next, &log).err()
                };
                let why = why.unwrap_or_else(|| panic!("{to}: opened, looked at {looked}, a checkpoint {checkpoint}"));
                assert!(says.iter().all(|said| why.contains(said)), "{to}: {why}");
            }
        };
        refused(&[("clients", "customers")], &["the log holds clients, which the program no longer declares"]);
        refused(
            &[("rate = 5", "rate = \"\""), ("rated(n: Int)", "rated(n: Text)")],
            &["the log holds rate", "the program says it is Text", "Int where Text is asked for", "retired rate"],
        );
        // A tag of an enum the log holds, in a row and by itself.
        refused(&[("Paid", "Settled")], &["the log holds clients", "state is", "the log holds state"]);
        // A name no event wrote is the program's: dropped, or started otherwise, it is not the log's.
        let without = opened(&SHOP.replace("shared never = 7\n", ""), &log).expect("a name never written is dropped");
        drop(without);
        let other = opened(&SHOP.replace("never = 7", "never = \"none\""), &log).expect("it starts otherwise");
        assert_eq!(other.read("never"), Some(&Value::text("none")));
        drop(other);
        // What the log holds and the program gives up, or names anew, opens.
        let retired = SHOP.replace("clients", "customers") + "\nretired clients\n";
        drop(opened(&retired, &log).expect("given up"));
        let named = SHOP
            .replace("clients", "customers")
            .replace("shared customers: List[Client] = []", "shared customers: List[Client] = [] was clients");
        let world = opened(&named, &log).expect("named anew");
        assert_eq!(world.read("customers").map(|rows| rows.items().len()), Some(1));
    }
    let _ = std::fs::remove_dir_all(&base);
}

// Each thing the program would lose of the log is said at once: a record without its step hid the name dropped and the
// job that waits for an effect gone, which were said one after another as each was mended.
#[test]
fn everything_a_program_would_lose_of_a_log_is_told_at_once() {
    let base = folder("all");
    let jobs = "shared told = 0
effect plan() {
  allow anyone
  after 1.day tell_all(3)
}
effect tell_all(n: Int) {
  allow caller == clock
  told <- told + n
}
";
    let first = format!("{SHOP}{jobs}");
    let log = base.join("app.log");
    let mut world = opened(&first, &log).expect("made");
    done(&mut world, "add", vec![Value::text("anna")]);
    done(&mut world, "rated", vec![Value::Int(500)]);
    done(&mut world, "plan", Vec::new());
    world.checkpoint_every(1);
    done(&mut world, "count", Vec::new());
    drop(world);
    let next = first
        .replace("  name: Text\n", "  name: Text\n  age: Int\n")
        .replace("name: name,", "name: name, age: 3,")
        .replace("rate", "tax")
        .replace("tell_all", "tell_some");
    for why in [
        World::reading(&compiled(&next), &log).err().expect("it is refused").join("\n"),
        opened(&next, &log).err().expect("it is refused"),
    ] {
        for said in ["write migrate Client 1 -> 2", "the log holds rate", "tell_all"] {
            assert!(why.contains(said), "{said}: {why}");
        }
        assert_eq!(why.lines().count(), 3, "{why}");
    }
    drop(opened(&first, &log).expect("the log is as it was"));
    let _ = std::fs::remove_dir_all(&base);
}

const FIRST: &str = "record Item {
  id: Id
  price: Int
}
shared items: List[Item] = []
effect add(price: Int) {
  allow anyone
  let id = Id.new()
  items[id] <- Item { id: id, price: price }
}
";

// Version 2 of an item, with a field of its own that a step and a call fill.
fn second(field: &str, value: &str) -> String {
    format!(
        "record Item {{
  id: Id
  price: Int
  {field}
}}
migrate Item 1 -> 2 (id: Id, price: Int) {{
  Item {{ id: id, price: price, {value} }}
}}
shared items: List[Item] = []
effect add(price: Int) {{
  allow anyone
  let id = Id.new()
  items[id] <- Item {{ id: id, price: price, {value} }}
}}
"
    )
}

#[test]
fn a_record_changed_again_at_the_same_version_is_told_once_an_event_of_it_is_written() {
    let base = folder("header");
    let log = base.join("app.log");
    done(&mut opened(FIRST, &log).expect("made"), "add", vec![Value::Int(1)]);
    let root = || read_root(&log).expect("a root").field("header").expect("a header").items()[0].clone();
    let (city, tax) = (second("city: Text", "city: \"Roma\""), second("tax: Int", "tax: 22"));
    // Opened and not written to, as while the step is being written, the log is still of the first version, and another
    // step may take its place.
    drop(opened(&city, &log).expect("a step"));
    assert_eq!(root().field("version"), Some(&Value::Int(1)));
    drop(opened(&tax, &log).expect("another step in its place"));
    // The first event of the new version is preceded by the root that says it.
    done(&mut opened(&city, &log).expect("a step"), "add", vec![Value::Int(2)]);
    assert_eq!(root().field("version"), Some(&Value::Int(2)));
    let why = opened(&tax, &log).err().expect("refused");
    assert!(why.contains("write migrate Item 2 -> 3 { tax: ... }"), "{why}");
    assert!(why.contains("migrate Item 1 -> 2 is not the one that made the rows of the log"), "{why}");
    let world = opened(&city, &log).expect("it opens as it was written");
    assert_eq!(world.read("items").map(|items| items.items().len()), Some(2));
    let _ = std::fs::remove_dir_all(&base);
}

// A record that only a pure makes is in no log: it changes, and goes, as a pure does.
#[test]
fn a_record_that_no_log_holds_changes_without_a_step() {
    let base = folder("computed");
    let log = base.join("app.log");
    let of = |record: &str, sum: &str| {
        format!(
            "record Item {{ id: Id, price: Int }}\n{record}\nshared items: List[Item] = []\n\
             pure doubled(n: Int) -> Int {{ {sum} }}\n\
             effect add(price: Int) {{\n  allow anyone\n  let id = Id.new()\n  items[id] <- Item {{ id: id, price: doubled(price) }}\n}}\n"
        )
    };
    let two = of("record Sum { a: Int, b: Int }", "let sum = Sum { a: n, b: n }\n  sum.a + sum.b");
    done(&mut opened(&two, &log).expect("made"), "add", vec![Value::Int(1)]);
    let records = || {
        let header = read_root(&log).expect("a root").field("header").expect("a header").clone();
        header.items().iter().map(|record| record.field("name").expect("a name").show()).collect::<Vec<_>>()
    };
    assert_eq!(records(), ["Item"]);
    let three =
        of("record Sum { a: Int, b: Int, c: Int }", "let sum = Sum { a: n, b: n, c: 0 }\n  sum.a + sum.b + sum.c");
    for text in [&three, &of("", "n * 2")] {
        let mut world = opened(text, &log).expect("it opens");
        done(&mut world, "add", vec![Value::Int(2)]);
        // The log says nothing that the version before does not read, so it is not kept as it was.
        assert!(!log.join("before").exists());
    }
    // One of an earlier build says every record, and holds no row of this one either.
    let mut root = read_root(&log).expect("a root");
    let said = |name: &str, field: &str| {
        record(vec![
            ("name", Value::text(name)),
            ("version", Value::Int(1)),
            ("hash", Value::text("")),
            ("fields", Value::List(vec![Value::text(field)].into())),
        ])
    };
    let held = root.field("header").expect("a header").items()[0].clone();
    for (name, is_read) in [("Sum", true), ("Gone", true), ("Item", false)] {
        let of_item = if name == "Item" { Vec::new() } else { vec![held.clone()] };
        let header = of_item.into_iter().chain([said(name, "z: Int")]).collect::<Vec<_>>();
        root = set_field(&root, "header", Value::List(header.into()));
        Store::open(&log, Reading::Whole).expect("the store").0.write_root(&root).expect("the root");
        assert_eq!(opened(&three, &log).is_ok(), is_read, "{name}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn rows_at_a_version_after_the_one_the_root_says_are_held_to_their_record() {
    let base = folder("stale");
    let log = base.join("app.log");
    done(&mut opened(FIRST, &log).expect("made"), "add", vec![Value::Int(1)]);
    let earlier = std::fs::read(log.join("root")).expect("the root");
    done(&mut opened(&second("city: Text", "city: \"Roma\""), &log).expect("a step"), "add", vec![Value::Int(2)]);
    // As a build before format 6 left it: the root still says the first version, which an event is past.
    std::fs::write(log.join("root"), earlier).expect("the root as it was");
    let why = opened(&second("tax: Int", "tax: 22"), &log).err().expect("refused");
    assert!(why.contains("a row of Item in the log is not a Item of the program"), "{why}");
    drop(opened(&second("city: Text", "city: \"Roma\""), &log).expect("it opens as it was written"));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_log_written_to_by_hand_takes_its_checkpoints() {
    let base = folder("by-hand");
    let log = base.join("app.log");
    for n in 1..=12 {
        let mut world = opened(SHOP, &log).expect("it opens");
        world.checkpoint_every(5);
        world.segment_bytes(400);
        done(&mut world, "count", Vec::new());
        assert_eq!(world.read("total"), Some(&Value::Int(n)));
        assert!(world.log().len() < 8, "{n}: it opens from its checkpoint, and reads {} events", world.log().len());
    }
    let world = opened(SHOP, &log).expect("it opens");
    assert_eq!(world.history().expect("the history reads").len(), 12);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn the_id_of_a_call_is_let_go_of_thirty_days_after_it_was_answered_however_often_the_log_is_opened() {
    let base = folder("ids");
    let log = base.join("app.log");
    let day = 86_400_000;
    let call = |world: &mut World, id: &str| {
        let (outcome, kept) = world.window_call("count", "anna", Vec::new(), Some(id));
        world.unlock(kept);
        assert!(matches!(outcome, Outcome::Done(_)), "{outcome:?}");
    };
    // Its first call is answered on the first day; every ten days the log is opened, a call moves its time, and a
    // checkpoint is written.
    for tenth in 0..4 {
        let mut world = opened(SHOP, &log).expect("it opens");
        world.checkpoint_every(1);
        world.session("anna", Some(Value::Id([7; 16])));
        world.advance(10 * day + 3_600_000).expect("the clock moves");
        call(&mut world, &format!("day {tenth}"));
        let before = world.read("total").cloned();
        call(&mut world, "first");
        // It is run the first time, answered after ten days and after twenty, and a new call after thirty.
        assert_eq!(world.read("total").cloned() == before, tenth == 1 || tenth == 2, "{tenth}");
        call(&mut world, &format!("day {tenth}, after"));
    }
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_new_person_costs_what_a_person_is_and_comes_back() {
    let base = folder("people");
    let log = base.join("app.log");
    let mut world = opened(SHOP, &log).expect("made");
    let bytes =
        |log: &Path| std::fs::metadata(log.join("segments").join(format!("{:016}.seg", 1))).expect("a segment").len();
    let root = std::fs::read(log.join("root")).expect("the root");
    let mut costs = Vec::new();
    let mut people = Vec::new();
    for n in 0..400 {
        let before = bytes(&log);
        refuse(None);
        people.push(world.account(&format!("token {n}")));
        costs.push((bytes(&log) - before, steps()));
    }
    // One write and one wait for the disk, of the same bytes for the first and for the four hundredth.
    assert!(costs.iter().all(|cost| *cost == costs[0]) && costs[0].0 < 256 && costs[0].1 == 2, "{:?}", costs[0]);
    assert_eq!(std::fs::read(log.join("root")).expect("the root"), root, "the root is not written again");
    // Those who come in one turn of a server share one wait.
    world.hold_commits();
    refuse(None);
    for n in 400..500 {
        people.push(world.account(&format!("token {n}")));
    }
    assert_eq!(steps(), 0);
    world.write_held().expect("written");
    assert_eq!(steps(), 2);
    assert_eq!(world.sign_out(&people[3], None, None), vec![token_key("token 3")]);
    world.write_held().expect("written");
    let check = |world: &World| {
        for (n, person) in people.iter().enumerate() {
            let held = world.person_of(&format!("token {n}"));
            assert_eq!(held.as_ref(), (n != 3).then_some(person), "{n}");
        }
    };
    drop(world);
    let mut world = opened(SHOP, &log).expect("it opens");
    check(&world);
    let next = world.account("another");
    assert!(!people.contains(&next), "an identity is not handed out twice");
    // From a checkpoint, and from the frames after one.
    world.checkpoint_every(1);
    for _ in 0..3 {
        done(&mut world, "count", Vec::new());
    }
    assert!(std::fs::read_dir(log.join("checkpoints")).expect("a folder").count() > 0);
    let last = world.account("the last");
    drop(world);
    let world = opened(SHOP, &log).expect("it opens");
    check(&world);
    assert_eq!((world.person_of("another"), world.person_of("the last")), (Some(next), Some(last)));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn a_root_that_holds_the_people_of_the_devices_gives_them_to_the_log_before_it_is_written_again() {
    use skelpy_core::log::frame::frame;
    use skelpy_core::value::{Rec, codec::encode};
    let base = folder("old-people");
    let (anna, bruno) = (Value::Id([1; 16]), Value::Id([2; 16]));
    // The root of a build of 0.6.0, of format 4, with two devices.
    let start = base.join("start.log");
    done(&mut opened(SHOP, &start).expect("made"), "count", Vec::new());
    let Some(Value::Rec(root)) = read_root(&start) else { panic!("a root") };
    let accounts = vec![(token_key("a").into(), anna.clone()), (token_key("b").into(), bruno.clone())];
    let mut fields: Vec<_> = root
        .fields()
        .into_iter()
        .filter(|(name, _)| !matches!(&**name, "accounts" | "format" | "archive" | "kinds"))
        .collect();
    fields.push(("accounts".into(), Value::Rec(Rec::sorted(accounts))));
    fields.push(("format".into(), Value::Int(4)));
    let bytes = encode(&Value::Rec(Rec::sorted(fields))).expect("bytes");
    std::fs::write(start.join("root"), [b"SKR1".to_vec(), frame(&bytes, None)].concat()).expect("the root");
    let act = |log: &Path| {
        let Ok(mut world) = opened(SHOP, log) else { return };
        assert_eq!(world.person_of("a"), Some(anna.clone()));
        world.account("c");
        let _ = world.call("count", "anna", Vec::new(), None);
    };
    let whole = base.join("whole.log");
    copy_tree(&start, &whole);
    refuse(None);
    act(&whole);
    let all = steps();
    for step in 1..=all {
        let log = base.join(format!("{step}.log"));
        copy_tree(&start, &log);
        refuse(Some(skelpy_runtime::disk::Refusal::From(step)));
        act(&log);
        refuse(None);
        for _ in 0..2 {
            let mut world = opened(SHOP, &log).unwrap_or_else(|why| panic!("{step} of {all}: {why}"));
            assert_eq!(
                (world.person_of("a"), world.person_of("b")),
                (Some(anna.clone()), Some(bruno.clone())),
                "{step}"
            );
            done(&mut world, "count", Vec::new());
        }
        let root = read_root(&log).expect("a root");
        assert_eq!(root.field("accounts"), Some(&Value::Rec(Rec::empty())), "{step}");
        assert_eq!(root.field("format"), Some(&Value::Int(6)), "{step}");
    }
    let _ = std::fs::remove_dir_all(&base);
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("a folder");
    for entry in std::fs::read_dir(from).expect("a folder") {
        let path = entry.expect("an entry").path();
        let into = to.join(path.file_name().expect("a name"));
        if path.is_dir() {
            copy_tree(&path, &into);
        } else {
            std::fs::copy(&path, &into).expect("a copy");
        }
    }
}
