//! The file of a log's keys when it is not there, is another log's, or was kept from before (docs/spec/log.md, "The keys
//! that are not there"): a log whose values are sealed with keys it does not have is not opened, and changes nothing, until
//! they are put back or given up; one kept from before gives back no key of a person forgotten since.

use skelpy_core::check::program::Program;
use skelpy_core::value::{Rec, Value};
use skelpy_runtime::log::keyfile::Held;
use skelpy_runtime::log::lost::{GivenUp, give_up};
use skelpy_runtime::log::restore::{Keep, restore};
use skelpy_runtime::log::store::{Reading, Store, read_root};
use skelpy_runtime::world::{Ids, SealedAway, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const PROGRAM: &str = "record Note {
  id: Id
  personal body of id: Text
}

shared notes: List[Note] = []
shared count = 0

effect write(personal body of caller: Text) {
  allow anyone
  notes[caller] <- Note { id: caller, body: body }
}

effect bump() {
  allow anyone
  count <- count + 1
}

effect forget_me() {
  allow anyone
  forget caller
}
";

fn compiled() -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(PROGRAM);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0;
    Arc::new(prog.map_err(|why| format!("{why:?}")).expect("it compiles"))
}

fn folder(what: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-lost-keys-{what}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

fn opened(prog: &Arc<Program>, path: &Path) -> Result<World, String> {
    World::open(prog, path, Ids::Seeded(5))
        .map(|mut world| {
            world.logs.echo = false;
            world
        })
        .map_err(|why| why.join("\n"))
}

fn person(name: &str) -> Value {
    let mut id = [0u8; 16];
    id[..name.len()].copy_from_slice(name.as_bytes());
    Value::Id(id)
}

fn write(world: &mut World, who: &str, text: &str) {
    assert!(world.call("write", who, vec![Value::text(text)], Some(person(who))).ok(), "{who} writes {text}");
}

// What each note holds, in the order they were written: none for one that is forgotten.
fn notes(world: &World) -> Vec<Option<String>> {
    let rows = world.read("notes").expect("the notes").items().to_vec();
    let body = |row: &Value| match row.field("body").map(Value::reveal) {
        Some(Value::Text(text)) => Some(text.to_string()),
        _ => None,
    };
    rows.iter().map(body).collect()
}

fn some(texts: &[&str]) -> Vec<Option<String>> {
    texts.iter().map(|text| Some((*text).to_string())).collect()
}

#[test]
fn a_log_without_the_file_of_its_keys_is_not_opened_until_it_is_back() {
    let (base, prog) = (folder("gone"), compiled());
    let (log, away) = (base.join("app.sky.log"), base.join("away"));
    let mut world = opened(&prog, &log).expect("made");
    // Nobody's value is in it yet, so there is no key to miss.
    assert!(world.call("bump", "anna", vec![], None).ok());
    drop(world);
    std::fs::remove_file(log.join("keys")).expect("the file goes");
    let mut world = opened(&prog, &log).expect("it holds no value of a person");
    write(&mut world, "anna", "a letter");
    drop(world);
    std::fs::rename(log.join("keys"), &away).expect("the file goes");
    let why = opened(&prog, &log).err().expect("it is not opened");
    assert!(why.contains("sealed with keys that are not in") && why.contains("forget lost-keys"), "{why}");
    assert!(!log.join("keys").exists(), "what does not open the log makes no file of keys");
    assert_eq!(World::reading(&prog, &log).expect("it reads").sealed_away(), SealedAway::All);
    // The keys of another log are not its own, and it is not written with them.
    let other = base.join("other.sky.log");
    write(&mut opened(&prog, &other).expect("made"), "bruno", "another log");
    std::fs::copy(other.join("keys"), log.join("keys")).expect("a file of keys");
    assert_eq!(opened(&prog, &log).err(), Some(why));
    std::fs::rename(&away, log.join("keys")).expect("the file comes back");
    let world = opened(&prog, &log).expect("it opens");
    assert_eq!(notes(&world), some(&["a letter"]));
    drop(world);
    assert_eq!(World::reading(&prog, &log).expect("it reads").sealed_away(), SealedAway::People(0));
    assert_eq!(give_up(&log, i64::MAX), Ok(None));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn keys_lost_for_good_are_given_up_and_the_log_goes_on() {
    let (base, prog) = (folder("given-up"), compiled());
    let log = base.join("app.sky.log");
    let mut world = opened(&prog, &log).expect("made");
    for who in ["anna", "bruno", "carla"] {
        write(&mut world, who, who);
    }
    assert!(world.call("forget_me", "carla", vec![], Some(person("carla"))).ok());
    drop(world);
    std::fs::remove_file(log.join("keys")).expect("the file goes");
    assert_eq!(give_up(&log, i64::MAX), Ok(Some(GivenUp { people: 2, last: 4 })));
    assert_eq!(give_up(&log, i64::MAX), Ok(None));
    let mut world = opened(&prog, &log).expect("it opens");
    assert_eq!(notes(&world), [None, None, None]);
    write(&mut world, "anna", "again");
    drop(world);
    let world = opened(&prog, &log).expect("it opens");
    assert_eq!(notes(&world), [Some("again".to_string()), None, None]);
    drop(world);
    assert_eq!(World::reading(&prog, &log).expect("it reads").sealed_away(), SealedAway::People(0));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_log_of_an_earlier_format_misses_its_keys_too() {
    let (base, prog) = (folder("earlier"), compiled());
    let (log, away) = (base.join("app.sky.log"), base.join("away"));
    write(&mut opened(&prog, &log).expect("made"), "anna", "a letter");
    // Its root is that of a build before, which did not say that a value was sealed.
    let root = read_root(&log).expect("the root");
    let Value::Rec(root) = root else { panic!("a root is a record") };
    let said = root.fields().into_iter().filter(|(name, _)| !["format", "sealed", "archive"].contains(&&**name));
    let root = Value::Rec(Rec::sorted(said.chain([("format".into(), Value::Int(4))]).collect()));
    Store::open(&log, Reading::Whole).expect("the store").0.write_root(&root).expect("written");
    std::fs::rename(log.join("keys"), &away).expect("the file goes");
    let why = opened(&prog, &log).err().expect("it is not opened");
    assert!(why.contains("sealed with keys that are not in"), "{why}");
    std::fs::rename(&away, log.join("keys")).expect("the file comes back");
    let world = opened(&prog, &log).expect("it opens");
    assert_eq!(notes(&world), some(&["a letter"]));
    drop(world);
    let root = read_root(&log).expect("the root");
    assert_eq!((root.field("format"), root.field("sealed")), (Some(&Value::Int(6)), Some(&Value::Bool(true))));
    std::fs::remove_file(log.join("keys")).expect("the file goes");
    assert_eq!(opened(&prog, &log).err(), Some(why));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_file_of_keys_kept_from_before_gives_back_nobody_forgotten_since() {
    let (base, prog) = (folder("old"), compiled());
    let (log, copy, before) = (base.join("app.sky.log"), base.join("copy.log"), base.join("before"));
    let mut world = opened(&prog, &log).expect("made");
    write(&mut world, "anna", "a letter");
    write(&mut world, "bruno", "a card");
    world.copy_log(&copy.display().to_string()).expect("a copy");
    drop(world);
    std::fs::copy(log.join("keys"), &before).expect("the keys are kept");
    let mut world = opened(&prog, &log).expect("it opens");
    assert!(world.call("forget_me", "anna", vec![], Some(person("anna"))).ok());
    write(&mut world, "carla", "a note");
    drop(world);
    // The file kept from before holds Anna's key, and not Carla's.
    std::fs::copy(&before, log.join("keys")).expect("the file kept is put back");
    assert_eq!(World::reading(&prog, &log).expect("it reads").sealed_away(), SealedAway::People(1));
    let world = opened(&prog, &log).expect("it opens");
    assert_eq!(notes(&world), [None, Some("a card".to_string()), None]);
    drop(world);
    let held = Held::read(&log.join("keys")).expect("the keys");
    let has = |name: &str| held.keys().get(&person(name).key()).is_some();
    assert_eq!((has("anna"), has("bruno")), (false, true));
    // Nor does a copy made before her forget.
    std::fs::copy(&before, log.join("keys")).expect("the file kept is put back");
    restore(&log, &copy, Keep::Lacked).expect("the copy is put back");
    assert_eq!(notes(&opened(&prog, &log).expect("it opens")), [None, Some("a card".to_string())]);
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn a_person_who_came_back_keeps_the_key_they_were_given_then() {
    let (base, prog) = (folder("back"), compiled());
    let log = base.join("app.sky.log");
    let mut world = opened(&prog, &log).expect("made");
    write(&mut world, "anna", "a letter");
    assert!(world.call("forget_me", "anna", vec![], Some(person("anna"))).ok());
    write(&mut world, "anna", "another");
    drop(world);
    assert_eq!(notes(&opened(&prog, &log).expect("it opens")), some(&["another"]));
    let _ = std::fs::remove_dir_all(base);
}
