//! What a write of a list, a map, or a set costs, and what it leaves in the log (docs/design/writes.md): the rows, the
//! items, or the entries the value written does not share with the one there, so a call that puts one thing among many
//! writes one, and the state read back from the log is the state.

use skelpy_core::check::program::Program;
use skelpy_core::log::event::event_value;
use skelpy_core::value::Value;
use skelpy_core::value::codec;
use skelpy_runtime::world::{Ids, World};
use std::sync::Arc;

fn compiled(text: &str) -> Arc<Program> {
    let source = skelpy_core::syntax::lexer::read_source(text);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"))
}

fn world(text: &str) -> World {
    let mut world = World::new(compiled(text), Ids::Seeded(5));
    world.logs.echo = false;
    world
}

fn done(world: &mut World, effect: &str, args: Vec<Value>) {
    let outcome = world.call(effect, "anna", args, None);
    assert!(outcome.ok(), "{effect}: {outcome:?} {:?}", world.logs.lines.last());
}

// What the last event of a world wrote, as a text shows it, and how many bytes it is.
fn written(world: &World) -> (String, usize) {
    let writes = &world.log().last().expect("an event").writes;
    (writes.show(), codec::size(writes).expect("bytes"))
}

fn ints(values: &[i64]) -> Vec<Value> {
    values.iter().copied().map(Value::Int).collect()
}

// A shelf of stones, each known by its id, with their labels, the weights seen, and how many stones are in each heap.
const SHELF: &str = "record Stone {
  id: Id
  weight: Int
}
shared stones: List[Stone] = []
shared labels: List[Text] = []
shared seen: Set[Int] = Set.of([])
shared heaps: Map[Int, Int] = [:]
pure stone(at: Int) -> List[Stone] {
  if Id.parse(\"{at}\".pad_start(32, \"0\")) is some(id) { [Stone { id: id, weight: at }] } else { [] }
}
effect fill(from: Int, to: Int) locks stones locks labels commits 1.mib {
  allow anyone
  stones <- stones + (from..to).flat_map(|at| stone(at))
  labels <- labels + (from..to).map(|at| \"label {at}\")
  seen <- (from..to).fold(seen, |all, at| all.with(at))
  heaps <- (from..to).fold(heaps, |all, at| all.with(at, 5))
}
effect add(weight: Int) locks stones {
  allow anyone
  stones <- stones + stone(weight)
}
effect front(weight: Int) locks stones {
  allow anyone
  stones <- stone(weight) + stones
}
effect among(at: Int, weight: Int) locks stones {
  allow anyone
  stones <- stones.slice(0, at) + stone(weight) + stones.skip(at)
}
effect out(at: Int) locks stones {
  allow anyone
  stones <- stones.slice(0, at) + stones.skip(at + 1)
}
effect weigh(at: Int, weight: Int) locks stones {
  allow anyone
  stones <- stones.map(|held| if held.weight == at { Stone { ..held, weight: weight } } else { held })
}
effect label(name: Text) locks labels {
  allow anyone
  labels <- labels + [name]
}
effect label_first(name: Text) locks labels {
  allow anyone
  labels <- [name] + labels
}
effect label_at(at: Int, name: Text) locks labels {
  allow anyone
  labels <- labels.slice(0, at) + [name] + labels.skip(at)
}
effect label_before(at: Int, name: Text) locks labels {
  allow anyone
  labels <- labels.slice(0, at) + ([name] + labels.skip(at))
}
effect unlabel_at(at: Int) locks labels {
  allow anyone
  labels <- labels.slice(0, at) + labels.skip(at + 1)
}
effect relabel(at: Int, name: Text) locks labels {
  allow anyone
  labels <- labels.with(at, name)
}
effect unlabel(name: Text) locks labels {
  allow anyone
  labels <- labels.filter(|held| held != name)
}
effect skip_labels(n: Int) locks labels {
  allow anyone
  labels <- labels.skip(n)
}
effect take_labels(n: Int) locks labels {
  allow anyone
  labels <- labels.take(n)
}
effect sort_labels() locks labels commits 1.mib {
  allow anyone
  labels <- labels.sort()
}
effect turn_labels() locks labels commits 1.mib {
  allow anyone
  labels <- labels.reverse()
}
effect see(n: Int) {
  allow anyone
  seen <- seen.with(n)
}
effect unsee(n: Int) {
  allow anyone
  seen <- seen.without(n)
}
effect put(heap: Int, n: Int) {
  allow anyone
  heaps <- heaps.with(heap, n)
}
effect empty(heap: Int) {
  allow anyone
  heaps <- heaps.without(heap)
}
";

// A shelf of as many stones, labels, weights seen, and heaps, filled two thousand at a time, as a commit holds.
fn shelf(many: i64) -> World {
    let mut world = world(SHELF);
    for from in (0..many).step_by(2_000) {
        done(&mut world, "fill", ints(&[from, (from + 2_000).min(many)]));
    }
    world
}

// The state a world reads back from its log is the state it has, name by name.
fn read_back(world: &World, when: &str) {
    let again = world.restarted();
    for name in ["stones", "labels", "seen", "heaps"] {
        assert_eq!(again.read(name), world.read(name), "{name}, {when}");
    }
}

#[test]
fn one_thing_written_among_many_is_what_the_event_holds() {
    // Twenty thousand labels are 250 000 bytes, four times what an effect that says nothing commits: each of these
    // calls wrote the whole of what it changed, and commits what it changed of it.
    let mut world = shelf(20_000);
    let (seven, made) = ("00000000000000000000000000000007", "00000000000000000000000000030000");
    let stone = |id: &str, weight: i64| format!("{{ id: {id}, weight: {weight} }}");
    let row = |id: &str, before: &str, after: &str| {
        format!("{{ stones: {{ k: rows, rows: [{{ after: {after}, before: {before}, id: {id} }}] }} }}")
    };
    for (effect, args, wrote) in [
        ("add", ints(&[30_000]), row(made, "none", &stone(made, 30_000))),
        ("weigh", ints(&[7, 70]), row(seven, &stone(seven, 7), &stone(seven, 70))),
        (
            "label",
            vec![Value::text("new")],
            "{ labels: { after: [[new]], at: [20000], before: [[]], k: items } }".into(),
        ),
        (
            "relabel",
            vec![Value::Int(9), Value::text("ninth")],
            "{ labels: { after: [[ninth]], at: [9], before: [[label 9]], k: items } }".into(),
        ),
        (
            "unlabel",
            vec![Value::text("label 12000")],
            "{ labels: { after: [[]], at: [12000], before: [[label 12000]], k: items } }".into(),
        ),
        ("skip_labels", ints(&[1]), "{ labels: { after: [[]], at: [0], before: [[label 0]], k: items } }".into()),
        ("take_labels", ints(&[19_998]), "{ labels: { after: [[]], at: [19998], before: [[new]], k: items } }".into()),
        ("see", ints(&[-1]), "{ seen: { after: [some(true)], before: [none], k: entries, keys: [-1] } }".into()),
        ("unsee", ints(&[5]), "{ seen: { after: [none], before: [some(true)], k: entries, keys: [5] } }".into()),
        ("put", ints(&[7, 1]), "{ heaps: { after: [some(1)], before: [some(5)], k: entries, keys: [7] } }".into()),
        ("empty", ints(&[8]), "{ heaps: { after: [none], before: [some(5)], k: entries, keys: [8] } }".into()),
    ] {
        done(&mut world, effect, args);
        let (said, bytes) = written(&world);
        assert_eq!(said, wrote, "{effect}");
        assert!(bytes < 300, "{effect}: {bytes} bytes");
    }
    read_back(&world, "after each kind of write");
}

// A write that leaves a list as it was writes nothing, and one that changes two places far apart writes the two, not
// what is between them.
// A write of rows finds its rows in the list there through an index, which the list the write leaves has too, however
// the program made it: one row after another put after a list that had no index, one put before it, and one after a
// list made again by a `map`, each read no other row to find its own. The bench of the world, `writes`, measures it.
#[test]
fn a_collection_written_whole_is_found_in_without_reading_its_rows() {
    let mut world = shelf(2_000);
    // How many rows are read to find the last row of the list the state holds.
    let read = |world: &World| match world.read("stones") {
        Some(Value::List(stones)) => {
            let last = stones.last().and_then(|stone| stone.field("id")).expect("a stone");
            stones.look_for(last).1
        }
        other => panic!("stones are {other:?}"),
    };
    assert_eq!(read(&world), 2_000);
    for (effect, args, rows) in [
        ("add", ints(&[30_000]), 0),
        ("add", ints(&[30_001]), 0),
        ("front", ints(&[30_002]), 0),
        ("add", ints(&[30_003]), 0),
        // A list made again is read whole by the write that makes it, and has no index until the next write.
        ("weigh", ints(&[7, 70]), 2_004),
        ("add", ints(&[30_004]), 0),
        ("front", ints(&[30_005]), 0),
    ] {
        done(&mut world, effect, args);
        assert_eq!(read(&world), rows, "{effect}");
    }
    read_back(&world, "written whole in each way");
}

// A value put in the middle of a long list, by its two parts joined around it, and one taken out of the middle, write
// that value and move no other: the event holds it alone, a row of a collection taken out is written by its id, and
// the list the state keeps is still found in without reading its rows. The bench of the world, `writes`, measures it.
#[test]
fn a_value_in_the_middle_of_a_list_is_written_alone() {
    let mut world = shelf(20_000);
    done(&mut world, "add", ints(&[30_000]));
    let (made, out) = ("00000000000000000000000000040000", "00000000000000000000000000009000");
    let stone = |id: &str, weight: i64| format!("{{ id: {id}, weight: {weight} }}");
    for (effect, args, wrote) in [
        (
            "label_at",
            vec![Value::Int(9_000), Value::text("nine thousand")],
            "{ labels: { after: [[nine thousand]], at: [9000], before: [[]], k: items } }".to_string(),
        ),
        (
            "label_before",
            vec![Value::Int(15_000), Value::text("before")],
            "{ labels: { after: [[before]], at: [15000], before: [[]], k: items } }".to_string(),
        ),
        (
            "unlabel_at",
            ints(&[9_000]),
            "{ labels: { after: [[]], at: [9000], before: [[nine thousand]], k: items } }".to_string(),
        ),
        (
            "among",
            ints(&[12_000, 40_000]),
            format!("{{ stones: {{ after: [[{}]], at: [12000], before: [[]], k: items }} }}", stone(made, 40_000)),
        ),
        (
            "out",
            ints(&[9_000]),
            format!("{{ stones: {{ k: rows, rows: [{{ after: none, before: {}, id: {out} }}] }} }}", stone(out, 9_000)),
        ),
    ] {
        done(&mut world, effect, args);
        let (shown, bytes) = written(&world);
        assert_eq!(shown, wrote, "{effect}");
        assert!(bytes < 200, "{effect} wrote {bytes} bytes");
    }
    // Values put at one place again and again use up the numbers between its rows, and the rows next to it are given
    // others: each event holds its one value all the same.
    for turn in 0..40_i64 {
        done(&mut world, "label_at", vec![Value::Int(5_000), Value::text(format!("line {turn}"))]);
        let (shown, bytes) = written(&world);
        assert_eq!(shown, format!("{{ labels: {{ after: [[line {turn}]], at: [5000], before: [[]], k: items }} }}"));
        assert!(bytes < 200, "the label of turn {turn} wrote {bytes} bytes");
        done(&mut world, "among", ints(&[5_000, 50_000 + turn]));
        let (shown, bytes) = written(&world);
        let put = stone(&format!("{:032}", 50_000 + turn), 50_000 + turn);
        assert_eq!(shown, format!("{{ stones: {{ after: [[{put}]], at: [5000], before: [[]], k: items }} }}"));
        assert!(bytes < 200, "the stone of turn {turn} wrote {bytes} bytes");
    }
    // The row put among the others is found through the index the list had before it, and so is every other.
    match world.read("stones") {
        Some(Value::List(stones)) => {
            assert_eq!(stones.len(), 20_041);
            for at in [0, 4_999, 5_000, 5_020, 5_040, 12_039, 12_040, 12_041, 20_040] {
                let id = stones.get(at).and_then(|stone| stone.field("id")).expect("a stone");
                assert_eq!(stones.look_for(id), (stones.slot_at(at), 0), "the stone at {at}");
            }
        }
        other => panic!("stones are {other:?}"),
    }
    read_back(&world, "values put in the middle and taken out of it");
}

#[test]
fn a_list_is_written_by_each_part_a_write_changed() {
    let mut world = shelf(4_000);
    world.session("anna", None);
    let before = world.seq();
    done(&mut world, "unlabel", vec![Value::text("no such label")]);
    assert_eq!(world.seq(), before, "nothing changed, and nothing is written");
    // What an effect writes twice is one write of the event, of what the call changed from its start to its end.
    let both = "shared labels: List[Text] = [\"a\", \"b\", \"c\", \"d\", \"e\", \"f\"]
effect both(first: Text, last: Text) locks labels {
  allow anyone
  labels <- labels.with(0, first)
  labels <- labels.with(5, last) + [\"g\"]
}
effect two(first: Text, last: Text) locks labels {
  allow anyone
  labels <- labels.enumerate().map(|(at, held)| if at == 1 { first } else if at == 4 { last } else { held })
}
effect rest() locks labels {
  allow anyone
  labels <- labels.skip(1)
}
";
    let mut small = self::world(both);
    done(&mut small, "both", vec![Value::text("A"), Value::text("F")]);
    // The first write of a name says what it started from, which no event holds.
    let wrote =
        "{ labels: { after: [[A], [F, g]], at: [0, 5], before: [[a], [f]], from: [a, b, c, d, e, f], k: items } }";
    assert_eq!(written(&small).0, wrote);
    // A list made again item by item holds each in the slot it had, when none was ever taken from the one there.
    done(&mut small, "two", vec![Value::text("B"), Value::text("E")]);
    assert_eq!(written(&small).0, "{ labels: { after: [[B], [E]], at: [1, 4], before: [[b], [e]], k: items } }");
    // After one was, each is in another slot: the list is told from the one there by its ends, and written from the
    // first item that differs to the last.
    done(&mut small, "rest", Vec::new());
    assert_eq!(written(&small).0, "{ labels: { after: [[]], at: [0], before: [[A]], k: items } }");
    done(&mut small, "two", vec![Value::text("x"), Value::text("y")]);
    assert_eq!(written(&small).0, "{ labels: { after: [[x, d, E, y]], at: [1], before: [[c, d, E, F]], k: items } }");
    let again = small.restarted();
    let labels = again.read("labels").map(Value::show);
    assert_eq!(labels.as_deref(), Some("[B, x, d, E, y, g]"));
}

// A list in another order, as one sorted or turned over is, is written from its first item out of place to its last.
#[test]
fn a_list_in_another_order_is_read_back_in_that_order() {
    let mut world = shelf(2_000);
    for (effect, args) in [
        ("turn_labels", Vec::new()),
        ("label", vec![Value::text("a late one")]),
        ("sort_labels", Vec::new()),
        ("label_first", vec![Value::text("zz")]),
        ("skip_labels", ints(&[3])),
        ("sort_labels", Vec::new()),
        ("take_labels", ints(&[0])),
        ("label", vec![Value::text("alone")]),
    ] {
        done(&mut world, effect, args);
        read_back(&world, effect);
    }
    assert_eq!(world.read("labels").map(Value::show).as_deref(), Some("[alone]"));
}

// A collection is written by its rows, each known by its id, and by its items when a write puts a row where a patch
// of rows could not: before the others. Both are read back, each over what the one before left.
#[test]
fn a_collection_written_by_its_rows_and_then_by_its_items_is_read_back_as_it_was() {
    let mut world = shelf(40);
    done(&mut world, "add", ints(&[100]));
    assert!(written(&world).0.starts_with("{ stones: { k: rows, "), "{}", written(&world).0);
    done(&mut world, "front", ints(&[200]));
    let first = "00000000000000000000000000000200";
    let wrote =
        format!("{{ stones: {{ after: [[{{ id: {first}, weight: 200 }}]], at: [0], before: [[]], k: items }} }}");
    assert_eq!(written(&world).0, wrote);
    done(&mut world, "weigh", ints(&[100, 1]));
    assert!(written(&world).0.starts_with("{ stones: { k: rows, "), "{}", written(&world).0);
    done(&mut world, "add", ints(&[300]));
    done(&mut world, "front", ints(&[400]));
    done(&mut world, "weigh", ints(&[200, 2]));
    read_back(&world, "rows, then items, then rows");
    let weight = |stone: &Value| match stone.field("weight") {
        Some(Value::Int(weight)) => *weight,
        other => panic!("{other:?}"),
    };
    let weights: Vec<i64> =
        world.read("stones").map_or(Vec::new(), |stones| stones.items().iter().map(weight).collect());
    assert_eq!((weights.len(), &weights[..3], &weights[41..]), (44, &[400, 2, 0][..], &[39, 1, 300][..]));
}

// Whatever a program does to what it holds, in any order, what its log gives back is what it holds: a few thousand
// writes of every kind, drawn from a seed, each read back.
#[test]
fn what_any_writes_leave_is_read_back_from_the_log() {
    let mut seed = 0x02f6_e2b1_u64;
    let mut draw = move |below: i64| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        i64::try_from(seed >> 33).expect("31 bits") % below.max(1)
    };
    let mut world = shelf(300);
    let mut next = 1_000;
    for step in 0..600 {
        let many = match world.read("labels") {
            Some(Value::List(labels)) => i64::try_from(labels.len()).expect("a length"),
            other => panic!("{other:?}"),
        };
        let (effect, args) = match draw(16) {
            0 | 1 => ("label", vec![Value::text(format!("label {}", draw(400)))]),
            2 => ("label_first", vec![Value::text(format!("first {step}"))]),
            3 if many > 0 => ("relabel", vec![Value::Int(draw(many)), Value::text(format!("again {step}"))]),
            4 => ("unlabel", vec![Value::text(format!("label {}", draw(400)))]),
            5 if draw(2) == 0 => ("label_at", vec![Value::Int(draw(many + 1)), Value::text(format!("at {step}"))]),
            5 => ("label_before", vec![Value::Int(draw(many + 1)), Value::text(format!("before {step}"))]),
            6 if many > 0 && draw(2) == 0 => ("unlabel_at", ints(&[draw(many)])),
            7 if draw(2) == 0 => ("skip_labels", ints(&[draw(4)])),
            6 => ("take_labels", ints(&[many - draw(4).min(many)])),
            7 if draw(8) == 0 => ("sort_labels", Vec::new()),
            7 if draw(8) == 0 => ("turn_labels", Vec::new()),
            8 | 9 => {
                next += 1;
                ("add", ints(&[next]))
            }
            10 if draw(4) == 0 => {
                next += 1;
                ("front", ints(&[next]))
            }
            11 if draw(3) == 0 => {
                next += 1;
                ("among", ints(&[draw(300), next]))
            }
            11 if draw(2) == 0 => ("out", ints(&[draw(300)])),
            10 | 11 => ("weigh", ints(&[draw(300), draw(9)])),
            12 => ("see", ints(&[draw(600)])),
            13 => ("unsee", ints(&[draw(600)])),
            14 => ("put", ints(&[draw(600), draw(9)])),
            _ => ("empty", ints(&[draw(600)])),
        };
        done(&mut world, effect, args);
        if step % 20 == 19 {
            read_back(&world, &format!("step {step}, after {effect}"));
        }
    }
}

// A list of what is some people's, whose items have no id, is written by its items: what each holds of a person is
// theirs in the log, and goes when they do, from the log and from the list, whichever items came and went before.
#[test]
fn what_a_list_written_by_its_items_holds_of_a_person_goes_with_them() {
    let notes = "record Note {
  owner: Id
  personal text of owner: Text
}
shared notes: List[Note] = []
effect note(who: Id, text: Text) locks notes {
  allow anyone
  notes <- notes + [Note { owner: who, text: text }]
}
effect first_out() locks notes {
  allow anyone
  notes <- notes.skip(1)
}
effect let_go(who: Id) {
  allow anyone
  forget who
}
";
    let person = |name: &str| {
        let mut id = [0u8; 16];
        id[..name.len()].copy_from_slice(name.as_bytes());
        Value::Id(id)
    };
    // The events of a world that say a text, and whether its list does.
    let saying = |world: &World, text: &str| {
        let events = world.log().iter().filter(|event| event_value(event).show().contains(text)).count();
        (events, world.read("notes").is_some_and(|notes| notes.show().contains(text)))
    };
    let mut world = world(notes);
    for (who, text) in [("dora", "a first word"), ("elio", "a walnut"), ("dora", "a second word"), ("fede", "a fig")] {
        done(&mut world, "note", vec![person(who), Value::text(text)]);
    }
    assert!(written(&world).0.contains("k: items"), "{}", written(&world).0);
    assert_eq!((saying(&world, "a walnut"), saying(&world, "a second word")), ((1, true), (1, true)));
    // One whose notes were each put there by a write of its items is found in the list.
    done(&mut world, "let_go", vec![person("elio")]);
    assert_eq!((saying(&world, "a walnut"), saying(&world, "a fig")), ((0, false), (1, true)));
    // A note of a person taken away leaves their other note theirs: it goes when they do.
    done(&mut world, "first_out", Vec::new());
    done(&mut world, "let_go", vec![person("dora")]);
    assert_eq!((saying(&world, "a first word"), saying(&world, "a second word")), ((0, false), (0, false)));
    assert_eq!(saying(&world, "a fig"), (1, true));
    // And of one read back from its log, the same.
    let mut again = world.restarted();
    assert_eq!(again.read("notes"), world.read("notes"));
    done(&mut again, "let_go", vec![person("fede")]);
    assert_eq!(saying(&again, "a fig"), (0, false));
}

// A record a program writes whole is read back as it is, whatever its fields are named and hold: a write of the whole
// says what was before and after, and only a write that does not is a patch.
#[test]
fn a_record_whose_fields_are_those_of_a_patch_is_read_back_as_the_record() {
    let cards = "record Card {
  k: Text
  keys: List[Int]
  at: List[Int]
  before: List[List[Int]]
  after: List[List[Int]]
  rows: List[Int]
  from: Int
}
shared card = Card { k: \"plain\", keys: [], at: [], before: [], after: [], rows: [], from: 0 }
shared cards: List[Card] = []
effect mark(k: Text) locks cards {
  allow anyone
  card <- Card { k: k, keys: [1], at: [0], before: [[2]], after: [[3]], rows: [4], from: 5 }
  cards <- [card] + cards
}
";
    let mut world = world(cards);
    for kind in ["rows", "entries", "items", "other"] {
        done(&mut world, "mark", vec![Value::text(kind)]);
        let again = world.restarted();
        assert_eq!(again.read("card"), world.read("card"), "{kind}");
        assert_eq!(again.read("cards"), world.read("cards"), "{kind}");
    }
}
