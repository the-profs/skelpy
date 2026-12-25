//! What a log written before format 6 holds otherwise (docs/spec/log.md): times as whole numbers and what an `Option`
//! holds as itself, read as times and as `some` wherever the program, or a step of its migrations, says one is, and left
//! as they are everywhere else.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::log::checkpoint::CheckpointData;
use skelpy_core::log::earlier::{Earlier, as_before, other_forms};
use skelpy_core::log::event::{Crossing, Event, PendingJob, args_hash, event_from, record};
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::{Personal, Rec, Value};
use std::sync::Arc;

const PROGRAM: &str = "record Hold {
  id: Id
  made: Time
  n: Int
  seen: List[Time]
  until: Option[Time]
  note: Option[Text]
  twice: Option[Option[Int]]
  personal born of id: Time
}

record Shelf {
  id: Id
  holds: List[Hold]
}

shared holds: List[Hold] = []
shared shelves: List[Shelf] = []
shared last = none
shared total = 0

effect hold(id: Id, at: Time, count: Int, all: List[Time]) -> Time {
  allow anyone
  last <- some(at)
  after 1.min hold(id, at, count, all)
  after 1.min hold(id, at, count, all) key id then hold(id, at, count, all) else hold(id, at, count, all)
  at
}

migrate Hold 1 -> 2 (id: Id, when: Time, n: Int) { Hold { id: id, start: when, n: n } }

migrate Hold 2 -> 3 {
  Hold { id: id, made: start, n: n, seen: [], until: none, note: none, twice: none, born: start }
}
";

fn program() -> Program {
    compile(parse(PROGRAM, None).expect("it parses")).expect("it compiles")
}

fn at(n: i64) -> Value {
    Value::Time(1_766_488_320_000 + n)
}

fn some(value: Value) -> Value {
    Value::Some(Arc::new(value))
}

fn list(items: Vec<Value>) -> Value {
    Value::List(items.into())
}

fn id(n: u8) -> Value {
    Value::Id([n; 16])
}

fn row(version: i64, fields: Vec<(&str, Value)>) -> Value {
    let fields = fields.into_iter().map(|(name, value)| (name.into(), value)).collect();
    Value::Rec(Rec::sorted_as(fields, Some(("Hold".into(), version))))
}

fn hold(n: u8) -> Value {
    let born = Personal { subject: id(n), value: at(-5), until: None, readers: Vec::new() };
    row(
        3,
        vec![
            ("id", id(n)),
            ("made", at(1)),
            ("n", Value::Int(7)),
            ("seen", list(vec![at(2), at(3)])),
            ("until", some(at(4))),
            ("note", some(Value::text("later"))),
            ("twice", some(some(Value::Int(3)))),
            ("born", Value::Personal(Arc::new(born))),
        ],
    )
}

fn args(n: u8) -> Vec<Value> {
    vec![id(n), at(1), Value::Int(1_766_488_320_000), list(vec![at(2)])]
}

fn event() -> Event {
    let shelf = Value::Rec(Rec::sorted_as(
        vec![("id".into(), id(9)), ("holds".into(), list(vec![hold(1), hold(2)]))],
        Some(("Shelf".into(), 1)),
    ));
    let change = |before: Value, after: Value| record(vec![("id", id(1)), ("before", before), ("after", after)]);
    let rows = |rows: Vec<Value>| record(vec![("k", Value::text("rows")), ("rows", list(rows))]);
    let old = row(1, vec![("id", id(3)), ("when", at(1)), ("n", Value::Int(2))]);
    let middle = row(2, vec![("id", id(3)), ("start", at(1)), ("n", Value::Int(2))]);
    let op = record(vec![
        ("op", Value::text("after")),
        ("name", Value::text("hold")),
        ("args", list(args(1))),
        ("at", Value::Int(5)),
        ("key", Value::text("hold|t:1")),
        ("undo", Value::text("hold")),
        ("undoArgs", list(args(2))),
        ("then", Value::text("hold")),
        ("thenArgs", list(args(3))),
    ]);
    event_from(&record(vec![
        ("seq", Value::Int(1)),
        ("time", Value::Int(1_766_488_320_000)),
        ("name", Value::text("hold")),
        ("args", list(args(1))),
        ("result", at(1)),
        (
            "writes",
            record(vec![
                ("holds", rows(vec![change(Value::None, hold(1)), change(old, middle)])),
                ("shelves", list(vec![shelf])),
                ("last", record(vec![("before", Value::None), ("after", some(at(1)))])),
                ("total", Value::Int(1_766_488_320_000)),
            ]),
        ),
        ("schedule", list(vec![op])),
    ]))
}

fn before(value: &Value) -> Value {
    as_before(value).unwrap_or_else(|| value.clone())
}

#[test]
fn an_event_of_before_is_read_as_one_of_now() {
    let prog = program();
    let earlier = Earlier::of(&prog);
    let now = event();
    let mut was = now.clone();
    for part in [&mut was.args, &mut was.result, &mut was.writes, &mut was.schedule] {
        *part = before(part);
        assert!(!part.any(&|held| matches!(held, Value::Time(_))));
        assert!(!part.any(&|held| matches!(held, Value::Some(held) if matches!(**held, Value::Text(_)))));
    }
    assert_ne!(was, now);
    assert_eq!(earlier.event(was), now);
    // An event of now is itself.
    assert_eq!(earlier.event(now.clone()), now);
}

#[test]
fn a_checkpoint_of_before_is_read_as_one_of_now() {
    let prog = program();
    let mut now = CheckpointData::default();
    now.schema.insert("Hold", 3);
    now.shared.insert("holds", list(vec![hold(1), hold(2)]));
    now.shared.insert("last", some(at(8)));
    now.shared.insert("total", Value::Int(1_766_488_320_000));
    now.pending.push(PendingJob { name: "hold".into(), args: args(1), at: 5, owner: None, tenant: None, sent: None });
    now.outbox.push(Crossing {
        intent: 1,
        ord: 0,
        source: "hold".into(),
        caller_key: String::new(),
        from: String::new(),
        name: "hold".into(),
        args: args(1),
        key: "hold|t:1".into(),
        else_name: "hold".into(),
        else_args: args(2),
        settles: false,
        at: 5,
        hash: String::new(),
        kind: String::new(),
        then_name: "hold".into(),
        then_args: args(3),
        exec: None,
        tenant: None,
        node: None,
    });
    let mut was = now.clone();
    for value in was.shared.values_mut() {
        *value = before(value);
    }
    for args in was
        .pending
        .iter_mut()
        .map(|job| &mut job.args)
        .chain(was.outbox.iter_mut().flat_map(|job| [&mut job.args, &mut job.else_args, &mut job.then_args]))
    {
        *args = args.iter().map(before).collect();
    }
    let read = Earlier::of(&prog).checkpoint(was);
    assert!(read.shared.iter().eq(now.shared.iter()));
    assert_eq!((read.pending, read.outbox), (now.pending, now.outbox));
}

#[test]
fn a_message_of_before_has_the_hash_it_had() {
    let was: Vec<Value> = args(1).iter().map(before).collect();
    assert_eq!(args_hash(&args(1), None), args_hash(&was, None));
    let seal = |value: &Value| value.reveal().clone();
    assert_eq!(args_hash(&args(1), Some(&seal)), args_hash(&was, Some(&seal)));
}

#[test]
fn a_message_sent_before_is_known_by_its_hash_however_its_options_were_written() {
    let seven = Value::Int(7);
    let two = some(some(seven.clone()));
    // What a build before wrote as an option of an option, the value bare, in one `some`, or in both, by its bytes.
    let written = [seven.clone(), some(seven.clone()), two.clone()];
    // The hash of a form is of what is left once one `some` is taken as what it holds.
    let as_was = |value: &Value| args_hash(&[some(value.clone()), Value::Int(1)], None);
    let as_now = |form: &[Value]| args_hash(form, None);
    let args = [two, Value::Int(1)];
    let forms = other_forms(&args);
    for was in &written[1..] {
        let known = as_now(&args) == as_was(was) || forms.iter().any(|form| as_now(form) == as_was(was));
        assert!(known, "{}", was.show());
    }
    assert!(forms.iter().any(|form| as_now(form) == as_now(&[seven.clone(), Value::Int(1)])));
    // Arguments without an option have one form, and those of another value are none of these.
    assert!(other_forms(&[seven.clone(), list(vec![Value::None])]).is_empty());
    let other = as_now(&[some(some(Value::Int(8))), Value::Int(1)]);
    assert!(forms.iter().all(|form| as_now(form) != other));
}
