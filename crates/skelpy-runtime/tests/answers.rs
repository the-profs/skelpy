//! What an effect that asks another system and then writes keeps of the answer: its event holds who was asked and what
//! came back, in the order asked, beside what it wrote; the answer to what held one person's data is that person's,
//! sealed in the store and cleared by their forget; and an effect that asks after it writes does not compile.

use skelpy_core::check::program::Program;
use skelpy_core::log::event::{Event, event_value};
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, World};
use std::path::{Path, PathBuf};
use std::sync::Arc;

// A program that asks a model, which in a test answers the prompt it was asked, and then writes: with a person's
// question, with a topic that is no one's, and with nothing asked.
const HELP: &str = "purpose support \"Answering a person's questions\"\n\nrecord Answer {\n  id: Id\n  personal text of id: Text for support\n}\n\nsecret helper = model(\"memory://helper\") keeps nothing\n\nshared answers: List[Answer] = []\nshared asked = 0\nshared last = \"\"\n\neffect ask_help(helper: secret, personal question of caller: Text) for support {\n  allow anyone\n  let said = helper.ask(\"Answer briefly: {question}\") for support\n  answers[caller] <- Answer { id: caller, text: said }\n  asked <- asked + 1\n}\n\neffect look_up(helper: secret, topic: Text) {\n  allow anyone\n  let said = helper.ask(\"Tell me about {topic}\")\n  last <- said\n  asked <- asked + 1\n}\n\neffect count() {\n  allow anyone\n  asked <- asked + 1\n}\n\neffect forget_me() {\n  allow anyone\n  forget caller\n}\n";

fn resolved(text: &str) -> Result<Program, String> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.map_err(|why| format!("{why:?}"))
}

fn compiled(text: &str) -> Arc<Program> {
    Arc::new(resolved(text).expect("it compiles"))
}

// A folder of its own for a store, empty.
fn folder(name: &str) -> PathBuf {
    let base = std::env::temp_dir().join(format!("skelpy-answers-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).expect("a folder");
    base
}

// The event of an effect, the last one of that name.
fn event_of(world: &World, name: &str) -> Event {
    let events = world.history().expect("the history reads");
    events.into_iter().rev().find(|event| event.name == name).unwrap_or_else(|| panic!("an event of {name}"))
}

// The one answer an event keeps: who was asked, and what came back.
fn one_answer(event: &Event) -> (String, Value) {
    let items = event.answers.items().to_vec();
    let [kept] = items.as_slice() else { panic!("one answer: {}", event.answers.show()) };
    (kept.field("from").map(Value::show).unwrap_or_default(), kept.field("answer").cloned().expect("an answer"))
}

// Every byte of the segments of a store.
fn segments(path: &Path) -> Vec<u8> {
    let entries = std::fs::read_dir(path.join("segments")).expect("segments");
    entries.flatten().flat_map(|entry| std::fs::read(entry.path()).expect("a segment")).collect()
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|window| window == text.as_bytes())
}

#[test]
fn an_effect_that_asks_and_then_writes_commits_one_event_with_the_answer_and_what_it_wrote() {
    let mut world = World::new(compiled(HELP), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call("look_up", "anna", vec![Value::text("tides")], None).ok());
    let events = world.history().expect("the history reads");
    assert_eq!(events.iter().filter(|event| event.name == "look_up").count(), 1, "the call commits once");
    let event = event_of(&world, "look_up");
    let (from, answer) = one_answer(&event);
    assert_eq!(from, "helper");
    assert_eq!(
        answer,
        Value::text("Tell me about tides"),
        "what was sent was no one's, and the answer is kept as it is"
    );
    // What it wrote after the answer is in the state, and in the same event.
    assert_eq!(world.read("asked"), Some(&Value::Int(1)));
    assert_eq!(world.read("last"), Some(&Value::text("Tell me about tides")));
    assert!(event.writes.field("asked").is_some() && event.writes.field("last").is_some(), "{}", event.writes.show());
    assert!(event_value(&event).field("answers").is_some(), "the event's value holds its answers");
}

#[test]
fn an_effect_that_asks_nothing_keeps_no_answers_and_its_event_has_no_such_field() {
    let mut world = World::new(compiled(HELP), Ids::Seeded(5));
    world.logs.echo = false;
    world.session("anna", None);
    assert!(world.call("count", "anna", Vec::new(), None).ok());
    let event = event_of(&world, "count");
    assert_eq!(event.answers, Value::None);
    assert!(event_value(&event).field("answers").is_none(), "{}", event_value(&event).show());
    assert_eq!(world.read("asked"), Some(&Value::Int(1)));
}

#[test]
fn the_answer_to_a_person_s_question_is_kept_only_where_the_program_files_it_under_them() {
    let base = folder("forget");
    let path = base.join("app.sky.log");
    let prog = compiled(HELP);
    let mut world = World::open(&prog, &path, Ids::Seeded(7)).expect("made");
    world.logs.echo = false;
    let anna = world.session("anna", None);
    assert!(world.call("ask_help", "anna", vec![Value::text("where is my parcel")], None).ok());
    assert_eq!(world.read("asked"), Some(&Value::Int(1)));
    // The event says who was asked, and keeps no answer to what held a person's data: nothing would seal it.
    let (from, answer) = one_answer(&event_of(&world, "ask_help"));
    assert_eq!((from.as_str(), &answer), ("helper", &Value::None));
    // No frame of the store holds the answer or the question as they are: the field the program wrote is sealed.
    let bytes = segments(&path);
    assert!(!holds(&bytes, "Answer briefly: where is my parcel"), "a person's answer is sealed");
    assert!(!holds(&bytes, "where is my parcel"), "and so is their question");
    assert!(holds(&bytes, "helper"), "who was asked is no one's");
    // Her forget clears what the program filed under her, in the world opened again from the store too.
    assert!(world.call("forget_me", "anna", Vec::new(), None).ok());
    drop(world);
    let again = World::open(&prog, &path, Ids::Seeded(7)).expect("opens again");
    let (_, answer) = one_answer(&event_of(&again, "ask_help"));
    assert_eq!(answer, Value::None);
    assert!(again.root().forgotten.contains(&anna.key()), "the root says anna was forgotten");
    drop(again);
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn an_effect_that_asks_after_it_writes_does_not_compile() {
    let late = "secret helper = model(\"memory://helper\") keeps nothing\n\nshared asked = 0\nshared last = \"\"\n\neffect ask_late(helper: secret, topic: Text) {\n  allow anyone\n  asked <- asked + 1\n  let said = helper.ask(\"Tell me about {topic}\")\n  last <- said\n}\n";
    let why = resolved(late).expect_err("refused");
    assert!(
        why.contains("effect ask_late asks helper after it writes, and the wait comes before the transaction"),
        "{why}"
    );
    // The same effect with the ask first compiles.
    let first = late.replace(
        "  asked <- asked + 1\n  let said = helper.ask(\"Tell me about {topic}\")\n",
        "  let said = helper.ask(\"Tell me about {topic}\")\n  asked <- asked + 1\n",
    );
    assert!(resolved(&first).is_ok(), "{:?}", resolved(&first).err());
}
