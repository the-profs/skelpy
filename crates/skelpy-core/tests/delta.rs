//! What a window is sent of a flow that changed, and what it holds after (`crates/skelpy-core/src/value/delta.rs`): a
//! delta takes any rows a window holds to any rows it is to hold; it says where a row goes only for the rows that are
//! not where the window keeps them, so a row put first in a window of 1000 rows sends that row and its place and not
//! the key of every row; and both sides cost the rows of the window, not their square.

use skelpy_core::value::delta::{apply_delta, is_delta, row_delta};
use skelpy_core::value::{Rec, Value, codec};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn id(n: u32) -> Value {
    let mut bytes = [0u8; 16];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    bytes[15] = 7;
    Value::Id(bytes)
}

fn row(n: u32, qty: i64) -> Value {
    let fields: Vec<(Arc<str>, Value)> = vec![
        ("id".into(), id(n)),
        ("label".into(), Value::text(format!("item number {n}"))),
        ("qty".into(), Value::Int(qty)),
    ];
    Value::Rec(Rec::sorted(fields))
}

fn list(rows: Vec<Value>) -> Value {
    Value::List(rows.into())
}

fn bytes(value: &Value) -> usize {
    codec::size(value).unwrap_or(usize::MAX)
}

// The delta from one to the other, and that a window that holds the one holds the other after it.
fn delta(before: &Value, after: &Value) -> Value {
    let delta = row_delta(Some(before), after);
    assert!(is_delta(&delta));
    assert_eq!(apply_delta(before, &delta).as_ref(), Some(after), "the delta {delta:?}");
    delta
}

fn field_len(delta: &Value, name: &str) -> Option<usize> {
    delta.field(name).map(|list| list.items().len())
}

// A small generator of numbers, the same on every machine.
struct Seeded(u64);

impl Seeded {
    fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        usize::try_from((self.0 >> 33) % (n as u64).max(1)).unwrap()
    }
}

#[test]
fn any_rows_are_taken_to_any_other_rows() {
    let mut random = Seeded(11);
    for round in 0..3000 {
        let size = random.below(if round % 10 == 0 { 300 } else { 12 });
        let before: Vec<Value> = (0..size).map(|n| row(u32::try_from(n).unwrap(), 1)).collect();
        let mut after = before.clone();
        for _ in 0..=random.below(5) {
            match random.below(6) {
                // A row changed where it is.
                0 if !after.is_empty() => {
                    let at = random.below(after.len());
                    let held = after[at].field("id").unwrap().clone();
                    after[at] = Value::Rec(Rec::sorted(vec![
                        ("id".into(), held),
                        ("label".into(), Value::text("changed")),
                        ("qty".into(), Value::Int(i64::try_from(round).unwrap())),
                    ]));
                }
                // A row gone.
                1 if !after.is_empty() => {
                    after.remove(random.below(after.len()));
                }
                // A row come, anywhere.
                2 => {
                    let at = random.below(after.len() + 1);
                    after.insert(at, row(10_000 + u32::try_from(round * 8 + random.below(8)).unwrap(), 0));
                }
                // A row moved.
                3 if !after.is_empty() => {
                    let moved = after.remove(random.below(after.len()));
                    after.insert(random.below(after.len() + 1), moved);
                }
                // Turned around, as a sort that goes the other way.
                4 => after.reverse(),
                // The window moves by some rows, as it scrolls.
                _ => {
                    let by = random.below(4);
                    after.drain(..by.min(after.len()));
                    for n in 0..by {
                        after.push(row(50_000 + u32::try_from(round * 4 + n).unwrap(), 0));
                    }
                }
            }
        }
        // Keys once each, as a window holds them.
        let mut seen = std::collections::HashSet::new();
        after.retain(|row| seen.insert(row.field("id").unwrap().show()));
        delta(&list(before.clone()), &list(after.clone()));
        assert_eq!(apply_delta(&list(Vec::new()), &row_delta(None, &list(after.clone()))), Some(list(after)));
    }
}

#[test]
fn rows_that_change_where_they_are_send_the_rows_alone() {
    let before = list(vec![row(1, 1), row(2, 2), row(3, 3)]);
    let after = list(vec![row(1, 1), row(3, 4), row(5, 5)]);
    let delta = delta(&before, &after);
    assert_eq!(delta.field("drop").unwrap().items(), &[id(2)][..]);
    assert_eq!(delta.field("upsert").unwrap().items(), &[row(3, 4), row(5, 5)][..]);
    assert_eq!((delta.field("order"), delta.field("place"), delta.field("at")), (None, None, None));
}

// A flow sorted down, or `from end`: the row that comes goes first, and the window's last row leaves. The window is
// sent that row, where it goes, and the key of the row gone: no key of the rows that stayed.
#[test]
fn a_row_put_first_in_a_window_of_a_thousand_rows_sends_that_row_and_its_place() {
    let before: Vec<Value> = (1..=1000).map(|n| row(n, 1)).collect();
    let mut after = vec![row(0, 1)];
    after.extend(before[..999].iter().cloned());
    let delta = delta(&list(before), &list(after));
    assert_eq!(field_len(&delta, "place"), Some(1));
    assert_eq!(delta.field("at").unwrap().items(), &[Value::Int(0)][..]);
    assert_eq!(field_len(&delta, "drop"), Some(1));
    assert_eq!(field_len(&delta, "upsert"), Some(1));
    assert_eq!(delta.field("order"), None);
    assert!(bytes(&delta) < 300, "{} bytes", bytes(&delta));
}

#[test]
fn a_row_put_in_the_middle_sends_that_row_and_its_place() {
    let before: Vec<Value> = (0..1000).map(|n| row(n * 2, 1)).collect();
    let mut after = before.clone();
    after.insert(500, row(999, 1));
    let delta = delta(&list(before), &list(after));
    assert_eq!(delta.field("at").unwrap().items(), &[Value::Int(500)][..]);
    assert!(bytes(&delta) < 300, "{} bytes", bytes(&delta));
}

// A row that moves from the end to the start is the one row placed: the others kept their order.
#[test]
fn a_row_moved_is_the_row_placed() {
    let before: Vec<Value> = (0..1000).map(|n| row(n, 1)).collect();
    let mut after = before.clone();
    let last = after.pop().unwrap();
    after.insert(0, last);
    let delta = delta(&list(before), &list(after));
    assert_eq!(field_len(&delta, "place"), Some(1));
    assert_eq!(field_len(&delta, "upsert"), Some(0));
}

// When most rows moved, the order of every row is sent, which says it in fewer bytes than each row's place.
#[test]
fn rows_turned_around_send_the_order() {
    let before: Vec<Value> = (0..100).map(|n| row(n, 1)).collect();
    let mut after = before.clone();
    after.reverse();
    let delta = delta(&list(before), &list(after));
    assert_eq!(field_len(&delta, "order"), Some(100));
    assert_eq!(delta.field("place"), None);
}

// New rows that go last, as a window that grows, are where a window puts them: no place is said.
#[test]
fn rows_that_come_last_need_no_place() {
    let before: Vec<Value> = (0..10).map(|n| row(n, 1)).collect();
    let mut after = before[3..].to_vec();
    after.extend((10..13).map(|n| row(n, 1)));
    let delta = delta(&list(before), &list(after));
    assert_eq!((delta.field("order"), delta.field("place")), (None, None));
}

// A delta of a few rows of a long list costs those rows and not the rows held: the list a window holds after it is the
// one before with those rows put in, replaced, taken away, or put elsewhere, and keeps the index of its keys, so the
// next delta finds its rows without reading every row. A row is found in it with none read.
#[test]
fn a_delta_of_a_few_rows_leaves_the_list_its_index() {
    let before: Vec<Value> = (0..1000).map(|n| row(n * 2, 1)).collect();
    let with = |change: &dyn Fn(&mut Vec<Value>)| {
        let mut after = before.clone();
        change(&mut after);
        after
    };
    let cases: [(&str, Vec<Value>); 7] = [
        ("a row changed", with(&|rows| rows[400] = row(800, 9))),
        ("a row gone", with(&|rows| drop(rows.remove(400)))),
        ("a row come last", with(&|rows| rows.push(row(5001, 1)))),
        ("a row come between two", with(&|rows| rows.insert(400, row(5001, 1)))),
        (
            "a row come first, and the last gone",
            with(&|rows| {
                rows.insert(0, row(5001, 1));
                rows.pop();
            }),
        ),
        (
            "a row put elsewhere",
            with(&|rows| {
                let moved = rows.remove(900);
                rows.insert(20, moved);
            }),
        ),
        (
            "three rows changed, two gone, two come",
            with(&|rows| {
                for at in [5, 500, 995] {
                    rows[at] = row(u32::try_from(at * 2).unwrap(), 7);
                }
                rows.remove(700);
                rows.remove(300);
                rows.insert(100, row(5001, 1));
                rows.insert(0, row(5003, 1));
            }),
        ),
    ];
    for (name, after) in cases {
        let held = list(before.clone());
        let next = apply_delta(&held, &delta(&held, &list(after.clone()))).unwrap();
        let (found, read) = next.items().look_for(&id(40));
        assert_eq!(
            (found.map(|slot| next.items().place(slot)), read),
            (after.iter().position(|row| *row == before[20]), 0),
            "{name}"
        );
        // And the delta after it is taken from that list as from any other.
        let then = with(&|rows| rows[30] = row(60, 3));
        delta(&next, &list(then));
    }
}

// A window whose rows are not those a delta is of is told so, and asks for its screen whole; it neither stops nor goes on
// with rows no one holds.
#[test]
fn a_delta_that_is_not_of_what_a_window_holds_is_said_to_be() {
    let before = list(vec![row(1, 1), row(2, 1)]);
    let of = |fields: Vec<(&str, Value)>| {
        let mut all = vec![("drop", list(Vec::new())), ("k", Value::text("delta")), ("upsert", list(vec![row(3, 1)]))];
        all.retain(|(name, _)| fields.iter().all(|(given, _)| given != name));
        all.extend(fields);
        apply_delta(
            &before,
            &Value::Rec(Rec::sorted(all.into_iter().map(|(name, value)| (name.into(), value)).collect())),
        )
    };
    assert_eq!(of(vec![]).map(|rows| rows.items().len()), Some(3));
    assert_eq!(of(vec![("drop", list(vec![id(9)]))]), None);
    assert_eq!(of(vec![("order", list(vec![id(1), id(9), id(2)]))]), None);
    let put = |key: Value, at: Value| of(vec![("place", list(vec![key])), ("at", list(vec![at]))]);
    assert_eq!(put(id(3), Value::Int(0)), Some(list(vec![row(3, 1), row(1, 1), row(2, 1)])));
    for (key, at) in
        [(id(9), Value::Int(0)), (id(2), Value::Int(7)), (id(2), Value::Int(-1)), (id(2), Value::text("x"))]
    {
        assert_eq!(put(key, at), None);
    }
    assert_eq!(apply_delta(&Value::Int(1), &row_delta(None, &before)), None);
}

// The least time of a run of `times` calls, of seven runs: what the machine's other work leaves out.
fn time<T>(times: u32, mut body: impl FnMut() -> T) -> Duration {
    std::hint::black_box(body());
    (0..7)
        .map(|_| {
            let started = Instant::now();
            for _ in 0..times {
                std::hint::black_box(body());
            }
            started.elapsed() / times
        })
        .min()
        .unwrap_or_default()
}

fn prepended(rows: u32) -> (Value, Value) {
    let before: Vec<Value> = (1..=rows).map(|n| row(n, 1)).collect();
    let mut after = vec![row(0, 1)];
    after.extend(before[..before.len() - 1].iter().cloned());
    (list(before), list(after))
}

fn all_changed(rows: u32) -> (Value, Value) {
    (list((0..rows).map(|n| row(n, 1)).collect()), list((0..rows).map(|n| row(n, 2)).collect()))
}

fn time_apply(before: &Value, after: &Value, times: u32) -> Duration {
    let delta = row_delta(Some(before), after);
    time(times, || apply_delta(before, &delta))
}

// Ten times the rows costs about ten times, not a hundred, on both sides: the window finds a row by its key and not by
// walking its rows, and puts them in order with each key worked out once.
#[test]
fn a_window_of_a_thousand_rows_costs_ten_times_one_of_a_hundred() {
    let (b100, a100) = all_changed(100);
    let (b1000, a1000) = all_changed(1000);
    let (t100, t1000) = (time_apply(&b100, &a100, 200), time_apply(&b1000, &a1000, 20));
    eprintln!("apply_delta, every row changed: 100 rows {t100:?}, 1000 rows {t1000:?}");
    assert!(t1000 < t100 * 30, "1000 rows cost {t1000:?}, the {t100:?} of 100 thirty times over");
    let (b100, a100) = prepended(100);
    let (b1000, a1000) = prepended(1000);
    let (t100, t1000) = (time_apply(&b100, &a100, 200), time_apply(&b1000, &a1000, 20));
    eprintln!("apply_delta, one row put first: 100 rows {t100:?}, 1000 rows {t1000:?}");
    assert!(t1000 < t100 * 30, "1000 rows cost {t1000:?}, the {t100:?} of 100 thirty times over");
    for (name, make) in [("every row changed", all_changed as fn(u32) -> (Value, Value)), ("one row first", prepended)]
    {
        let (b100, a100) = make(100);
        let (b1000, a1000) = make(1000);
        let t100 = time(200, || row_delta(Some(&b100), &a100));
        let t1000 = time(20, || row_delta(Some(&b1000), &a1000));
        eprintln!("row_delta, {name}: 100 rows {t100:?}, 1000 rows {t1000:?}");
        assert!(t1000 < t100 * 30, "1000 rows cost {t1000:?}, the {t100:?} of 100 thirty times over");
    }
}
