//! The rows an effect keeps for what a field of theirs holds (docs/design/library.md, "An index is still found"): found
//! in a collection through an index of the field, which each commit brings on. So what the effect gives is what going
//! over every row gives, while calls go on writing the collection, and when the log is read back.

use skelpy_core::check::program::Program;
use skelpy_core::value::Value;
use skelpy_runtime::world::{Ids, Outcome, World};
use std::sync::Arc;

// Parcels in depots. `heavy` and `waiting` keep the rows of a depot, which are found; `every` tests each row.
const DEPOTS: &str = "record Parcel {
  id: Id
  depot: Int
  weight: Int
  sent: Bool
}
shared parcels: List[Parcel] = []
effect take_in(depot: Int, weight: Int) -> Id locks parcels {
  allow anyone
  let id = Id.new()
  parcels[id] <- Parcel { id: id, depot: depot, weight: weight, sent: false }
  id
}
effect carry(id: Id, depot: Int) locks parcels {
  allow anyone
  if parcels[id] is some(held) {
    parcels[id].depot <- depot
  }
}
effect send(id: Id) locks parcels {
  allow anyone
  if parcels[id] is some(held) {
    parcels[id].sent <- true
  }
}
effect lose(id: Id) locks parcels {
  allow anyone
  parcels <- parcels.filter(|parcel| parcel.id != id)
}
effect heavy(depot: Int) -> Int locks parcels {
  allow anyone
  parcels.count(|parcel| parcel.depot == depot and parcel.weight > 4)
}
effect waiting(depot: Int) -> List[Id] locks parcels {
  allow anyone
  parcels.filter(|parcel| parcel.sent == false and parcel.depot == depot).map(|parcel| parcel.id)
}
effect every(depot: Int) -> Int locks parcels {
  allow anyone
  parcels.count(|parcel| (parcel.depot == depot) == true and parcel.weight > 4)
}
";

fn world() -> World {
    let source = skelpy_core::syntax::lexer::read_source(DEPOTS);
    let tree = skelpy_runtime::disk::DiskTree::new(std::env::temp_dir());
    let prog: Arc<Program> =
        Arc::new(skelpy_core::package::read::resolve_program(&source, &tree, "app.sky", false).0.expect("it compiles"));
    let mut world = World::new(prog, Ids::Seeded(7));
    world.logs.echo = false;
    world
}

fn gave(world: &mut World, effect: &str, args: Vec<Value>) -> Value {
    match world.call(effect, "anna", args, None) {
        Outcome::Done(value) => value,
        other => panic!("{effect}: {other:?} {:?}", world.logs.lines.last()),
    }
}

// A parcel as the test knows it: its id, its depot, its weight, and whether it was sent.
type Parcel = (Value, i64, i64, bool);

// What the effects say of a depot is what the parcels the test knows say, and what testing each row says.
fn agree(world: &mut World, known: &[Parcel], when: &str) {
    for depot in 0..8 {
        let heavy = known.iter().filter(|(_, at, weight, _)| *at == depot && *weight > 4).count();
        let heavy = Value::Int(i64::try_from(heavy).expect("few"));
        let waiting: Vec<Value> =
            known.iter().filter(|(_, at, _, sent)| *at == depot && !sent).map(|(id, ..)| id.clone()).collect();
        assert_eq!(gave(world, "heavy", vec![Value::Int(depot)]), heavy, "heavy in {depot}, {when}");
        assert_eq!(gave(world, "every", vec![Value::Int(depot)]), heavy, "every in {depot}, {when}");
        assert_eq!(gave(world, "waiting", vec![Value::Int(depot)]), Value::List(waiting.into()), "in {depot}, {when}");
    }
}

// Whether the collection has an index of a field, which a list has a stamp of once it was found in by it.
fn indexed(world: &World, field: &str, key: &Value) -> bool {
    let Some(Value::List(parcels)) = world.read("parcels") else { panic!("the parcels") };
    parcels.stamp(field, key).is_some()
}

#[test]
fn an_effect_finds_the_rows_a_field_says_as_calls_write_the_collection() {
    let mut world = world();
    let mut known: Vec<Parcel> = Vec::new();
    // Numbers that go round, the same each time.
    let mut turn = 0_i64;
    let mut next = |most: i64| {
        turn = (turn * 1_103_515_245 + 12_345) % 2_147_483_648;
        (turn / 65_536) % most
    };
    for step in 0..600 {
        match (next(10), known.is_empty()) {
            (0..=5, _) | (_, true) => {
                let (depot, weight) = (next(7), next(9));
                let id = gave(&mut world, "take_in", vec![Value::Int(depot), Value::Int(weight)]);
                known.push((id, depot, weight, false));
            }
            (6 | 7, _) => {
                let (at, depot) = (usize::try_from(next(1000)).expect("a place") % known.len(), next(8));
                gave(&mut world, "carry", vec![known[at].0.clone(), Value::Int(depot)]);
                known[at].1 = depot;
            }
            (8, _) => {
                let at = usize::try_from(next(1000)).expect("a place") % known.len();
                gave(&mut world, "send", vec![known[at].0.clone()]);
                known[at].3 = true;
            }
            _ => {
                let at = usize::try_from(next(1000)).expect("a place") % known.len();
                gave(&mut world, "lose", vec![known.remove(at).0]);
            }
        }
        // While the parcels are few they are gone over, and then found: both say the same, at each step for a while and
        // then now and again.
        if step < 80 || step % 37 == 0 {
            agree(&mut world, &known, &format!("step {step}"));
        }
    }
    agree(&mut world, &known, "at the end");
    assert!(known.len() > 200, "{} parcels", known.len());
    // The collection has the index of each field it was found by, which a commit that writes rows brings on.
    assert!(indexed(&world, "depot", &Value::Int(3)) && indexed(&world, "sent", &Value::Bool(false)));
    let id = gave(&mut world, "take_in", vec![Value::Int(3), Value::Int(8)]);
    known.push((id, 3, 8, false));
    assert!(indexed(&world, "depot", &Value::Int(3)), "after a parcel taken in");
    gave(&mut world, "carry", vec![known[5].0.clone(), Value::Int(3)]);
    known[5].1 = 3;
    assert!(indexed(&world, "depot", &Value::Int(3)), "after a parcel carried");
    agree(&mut world, &known, "with the index brought on");
    // A collection written whole is a list made again, with no index: it is gone over the next time, and found in
    // from the one after.
    gave(&mut world, "lose", vec![known.remove(9).0]);
    assert!(!indexed(&world, "depot", &Value::Int(3)));
    let heavy = known.iter().filter(|(_, at, weight, _)| *at == 3 && *weight > 4).count();
    let heavy = Value::Int(i64::try_from(heavy).expect("few"));
    assert_eq!(gave(&mut world, "heavy", vec![Value::Int(3)]), heavy);
    assert!(!indexed(&world, "depot", &Value::Int(3)));
    assert_eq!(gave(&mut world, "heavy", vec![Value::Int(3)]), heavy);
    assert!(indexed(&world, "depot", &Value::Int(3)));
    agree(&mut world, &known, "found in again");
    // A world that reads the log back finds the same, with no index yet and with one.
    let mut again = world.restarted();
    assert!(!indexed(&again, "depot", &Value::Int(3)));
    for _ in 0..3 {
        assert_eq!(gave(&mut again, "heavy", vec![Value::Int(3)]), gave(&mut world, "every", vec![Value::Int(3)]));
    }
    assert!(indexed(&again, "depot", &Value::Int(3)));
}

// A collection is asked by a field once in a call, and written by the call or by the next: what it was asked by is known
// of the list each commit leaves, so the second call that asks finds the rows, though no list was asked twice.
#[test]
fn a_collection_asked_once_before_each_write_is_found_in_from_the_second_call() {
    let mut world = world();
    for parcel in 0..40 {
        gave(&mut world, "take_in", vec![Value::Int(parcel % 4), Value::Int(parcel % 9)]);
    }
    assert_eq!(gave(&mut world, "heavy", vec![Value::Int(1)]), Value::Int(4));
    assert!(!indexed(&world, "depot", &Value::Int(1)));
    let id = gave(&mut world, "take_in", vec![Value::Int(1), Value::Int(8)]);
    gave(&mut world, "send", vec![id]);
    assert!(!indexed(&world, "depot", &Value::Int(1)));
    assert_eq!(gave(&mut world, "heavy", vec![Value::Int(1)]), Value::Int(5));
    assert!(indexed(&world, "depot", &Value::Int(1)));
}
