//! A parameter that is not personal and that a write puts in a person's field is kept in the log as theirs, whatever it
//! goes through on its way: an operator, a pure, a name a test finds, the body of a `map` or a `fold`, a tuple, or a
//! map. A forget of the person then leaves it nowhere.

use skelpy_core::log::event::event_value;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, World};
use std::sync::Arc;

const PROGRAM: &str = r#"record Person {
  id: Id
  personal name of id: Text
}

record Book {
  id: Id
  people: List[Person]
  by_name: Map[Int, Person]
}

shared people: List[Person] = []
shared books: List[Book] = []

pure person(who: Id, name: Text) -> Person { Person { id: who, name: name } }
pure twice(who: Id, name: Text) -> List[Person] { [person(who, name), person(who, "{name}!")] }
pure once(who: Id, names: List[Text]) -> List[Person] { map(names) { name in person(who, name) } }
pure two(who: Id, names: List[Text]) -> List[Person] { once(who, names) }
pure three(who: Id, names: List[Text]) -> List[Person] { two(who, names) }
pure four(who: Id, names: List[Text]) -> List[Person] { three(who, names) }
pure five(who: Id, names: List[Text]) -> List[Person] { four(who, names) }

effect start() {
  allow anyone
  books[caller] <- Book { id: caller, people: [], by_name: [:] }
}

effect by_pure(name: Text) {
  allow anyone
  people[caller] <- person(caller, name)
}

effect by_pures(name: Text) {
  allow anyone
  books[caller].people <- twice(caller, name)
}

effect by_depth(name: Text) {
  allow anyone
  books[caller].people <- five(caller, [name])
}

effect by_plus(name: Text) {
  allow anyone
  if books[caller] is some(b) { books[caller].people <- b.people + [person(caller, name)] }
}

effect by_append(name: Text) {
  allow anyone
  if books[caller] is some(b) { books[caller].people <- append(b.people, Person { id: caller, name: name }) }
}

effect by_test(name: Option[Text]) {
  allow anyone
  if name is some(found) { people[caller] <- Person { id: caller, name: found } }
}

effect by_if(name: Option[Text]) {
  allow anyone
  people[caller] <- Person { id: caller, name: if name is some(found) { found } else { "" } }
}

effect by_map(names: List[Text]) {
  allow anyone
  books[caller].people <- map(names) { one in Person { id: caller, name: one } }
}

effect by_fold(names: List[Text]) {
  allow anyone
  books[caller].people <- fold(names, []) { all, one in all + [Person { id: caller, name: one }] }
}

effect by_tuple(pair: (Int, Text)) {
  allow anyone
  let (n, name) = pair
  people[caller] <- Person { id: caller, name: name }
}

effect by_with(name: Text) {
  allow anyone
  if books[caller] is some(b) { books[caller].by_name <- b.by_name.with(1, Person { id: caller, name: name }) }
}

effect by_entries(name: Text) {
  allow anyone
  books[caller].by_name <- [1: person(caller, name)]
}

effect leave() {
  allow anyone
  forget caller
}
"#;

fn world() -> World {
    let source = skelpy_core::syntax::lexer::read_source(PROGRAM);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let read = skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false);
    let mut world = World::new(Arc::new(read.0.expect("it compiles")), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("anna", None);
    world
}

#[test]
fn a_forget_leaves_nothing_of_a_person_in_what_their_calls_were_given() {
    let name = || Value::text("Annabella");
    let list = || Value::List(vec![name()].into());
    let given = [
        ("by_pure", name()),
        ("by_pures", name()),
        ("by_depth", name()),
        ("by_plus", name()),
        ("by_append", name()),
        ("by_test", Value::Some(Arc::new(name()))),
        ("by_if", Value::Some(Arc::new(name()))),
        ("by_map", list()),
        ("by_fold", list()),
        ("by_tuple", Value::Tuple([Value::Int(1), name()].into())),
        ("by_with", name()),
        ("by_entries", name()),
    ];
    for (effect, arg) in given {
        let mut world = world();
        assert!(world.call("start", "anna", Vec::new(), None).ok());
        assert!(world.call(effect, "anna", vec![arg], None).ok(), "{effect}");
        let said = |world: &World| {
            world
                .log()
                .iter()
                .map(|event| event_value(event).show())
                .filter(|event| event.contains("Annabella"))
                .count()
        };
        assert_eq!(said(&world), 1, "{effect}");
        assert!(world.call("leave", "anna", Vec::new(), None).ok());
        assert_eq!(said(&world), 0, "{effect} leaves the name in the log");
    }
}
