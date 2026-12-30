//! What a write changed of a list whose rows are not each known by an `id` (docs/spec/log.md, "A write"): the items at
//! each place it changed, as they were and as they are, so a write of one item costs that item in the log and not the
//! list it is in.

use super::event::record;
use crate::value::Value;
use crate::value::list::{List, Slot, shared_ends};

/// Whether a write is of items.
#[must_use]
pub fn is_item_patch(value: &Value) -> bool {
    matches!(value.field("k"), Some(Value::Text(kind)) if &**kind == "items")
}

// The items at a place of the list before a write, and those that are there after it.
struct Part {
    at: usize,
    before: Vec<Value>,
    after: Vec<Value>,
}

impl Part {
    // What changed of the items at a place, as they were and as they are: without those at its ends that are what they
    // were, none when that is each of them. A list made again, whose items are in other slots than they were, is so
    // written from the first that differs to the last. An item that is the same one is not read to tell.
    fn of(at: usize, before: &[&Value], after: &[&Value]) -> Option<Part> {
        let (head, tail) = shared_ends(before, after, |a, b| a.same(b) || a == b);
        let within = |items: &[&Value]| items[head..items.len() - tail].iter().copied().cloned().collect::<Vec<_>>();
        let (before, after) = (within(before), within(after));
        (!before.is_empty() || !after.is_empty()).then_some(Part { at: at + head, before, after })
    }
}

fn patch(parts: impl IntoIterator<Item = Part>) -> Value {
    let (mut at, mut before, mut after) = (Vec::new(), Vec::new(), Vec::new());
    for part in parts {
        at.push(Value::Int(i64::try_from(part.at).unwrap_or(i64::MAX)));
        before.push(Value::List(part.before.into()));
        after.push(Value::List(part.after.into()));
    }
    let list = |items: Vec<Value>| Value::List(items.into());
    record(vec![("k", Value::text("items")), ("at", list(at)), ("before", list(before)), ("after", list(after))])
}

/// The items a write changed, `{k: "items", at, before, after}`, from the list before to the list after: three lists of
/// one length, the places in the list before, from the first, and in the same places the items that were there and
/// those that are there after, either of which may be none. This one says a single part, from the first item that is
/// not what it was to the last, found by reading both lists: it is the patch of a list made again. None when the two
/// are not both lists, and the write is then of the whole value.
#[must_use]
pub fn item_patch(before: &Value, after: &Value) -> Option<Value> {
    let (Value::List(was), Value::List(now)) = (before, after) else { return None };
    if was.same(now) {
        return Some(patch(None));
    }
    let (prev, next): (Vec<&Value>, Vec<&Value>) = (was.iter().collect(), now.iter().collect());
    Some(patch(Part::of(0, &prev, &next)))
}

/// The items a write changed, when it says which slots of the list it touched, or they were found through what the
/// two lists do not share: each slot's item as it was and as it is, those next to each other as one part, so the
/// patch costs the items written and not the items the list holds.
#[must_use]
pub fn item_patch_at(before: &List, after: &List, slots: &[Slot]) -> Value {
    let mut slots = slots.to_vec();
    slots.sort_unstable();
    slots.dedup();
    // Each stretch of slots next to one another: where it begins, and the items in them before and after.
    let mut runs: Vec<(usize, Vec<&Value>, Vec<&Value>)> = Vec::new();
    for slot in slots {
        let (was, now) = (before.row(slot), after.row(slot));
        if was == now {
            continue;
        }
        // The place of the item in the list before, or, of one made, the place it is put before.
        let at = before.place(slot);
        match runs.last_mut().filter(|(from, gone, _)| from + gone.len() == at) {
            Some((_, gone, came)) => {
                gone.extend(was);
                came.extend(now);
            }
            None => runs.push((at, was.into_iter().collect(), now.into_iter().collect())),
        }
    }
    patch(runs.iter().filter_map(|(at, gone, came)| Part::of(*at, gone, came)))
}

/// Each part of a patch: its place in the list before, the items that were there, and those that are there after.
pub fn parts(patch: &Value) -> impl DoubleEndedIterator<Item = (usize, &List, &List)> {
    let list = |name: &str| patch.field(name).map_or(List::empty(), Value::items);
    let places: Vec<usize> = list("at")
        .iter()
        .map(|at| match at {
            Value::Int(at) => usize::try_from(*at).unwrap_or(usize::MAX),
            _ => usize::MAX,
        })
        .collect();
    let sides: Vec<(&List, &List)> =
        list("before").iter().map(Value::items).zip(list("after").iter().map(Value::items)).collect();
    places.into_iter().zip(sides).map(|(at, (before, after))| (at, before, after))
}

/// A list with the items of a patch: each part put in its place, from the last to the first, so the places of the
/// list before hold for each.
#[must_use]
pub fn apply_items(current: &Value, patch: &Value) -> Value {
    let mut next = current.items().clone();
    for (at, before, after) in parts(patch).rev() {
        next = next.spliced(at, before.len(), &after.to_vec());
    }
    Value::List(next)
}

#[cfg(test)]
mod tests {
    use super::{apply_items, is_item_patch, item_patch, item_patch_at, parts};
    use crate::value::list::{List, Slot};
    use crate::value::{Value, codec};

    fn texts(from: i64, to: i64) -> List {
        (from..to).map(|n| Value::text(format!("label {n}"))).collect()
    }

    // The slots of the rows two lists do not share, and those of the rows of either alone.
    fn apart(now: &List, was: &List) -> Vec<Slot> {
        now.apart_from(was).expect("few rows apart")
    }

    #[test]
    fn a_write_of_one_item_is_that_item_and_gives_the_list_again() {
        let was = texts(0, 10_000);
        // An item put after the last, one changed, one taken away, and one put before the first.
        let pushed = was.push(Value::text("new"));
        let set = pushed.set(pushed.slot_at(7).expect("a slot"), Value::text("seven"));
        let dropped = set.remove(set.slot_at(4_000).expect("a slot"));
        let now = List::from(vec![Value::text("first")]).concat(&dropped);
        let patch = item_patch_at(&was, &now, &apart(&now, &was));
        assert!(is_item_patch(&patch) && codec::size(&patch).expect("bytes") < 300, "{}", patch.show());
        assert_eq!(
            parts(&patch).map(|(at, before, after)| (at, before.len(), after.len())).collect::<Vec<_>>(),
            [(0, 0, 1), (7, 1, 1), (4_000, 1, 0), (10_000, 0, 1)]
        );
        assert_eq!(apply_items(&Value::List(was.clone()), &patch), Value::List(now.clone()));
        // The same list changes nothing.
        assert_eq!(parts(&item_patch_at(&now, &now, &apart(&now, &now))).count(), 0);
        assert_eq!(
            item_patch(&Value::List(now.clone()), &Value::List(now)).map(|patch| parts(&patch).count()),
            Some(0)
        );
        assert_eq!(item_patch(&Value::List(was), &Value::Int(1)), None);
    }

    #[test]
    fn items_next_to_each_other_are_one_part() {
        let was = texts(0, 100);
        let mut now = was.clone();
        for place in [10, 11, 12] {
            now = now.set(now.slot_at(place).expect("a slot"), Value::Int(0));
        }
        let now = now.remove(now.slot_at(13).expect("a slot")).push(Value::Int(1)).push(Value::Int(2));
        let patch = item_patch_at(&was, &now, &apart(&now, &was));
        assert_eq!(
            parts(&patch).map(|(at, before, after)| (at, before.len(), after.len())).collect::<Vec<_>>(),
            [(10, 4, 3), (100, 0, 2)]
        );
        assert_eq!(apply_items(&Value::List(was), &patch), Value::List(now));
    }

    #[test]
    fn a_list_made_again_is_written_from_its_first_item_that_changed_to_its_last() {
        let was = texts(0, 1_000);
        // Made again without one item, as a `filter` makes it: no row of it is in the slot it had.
        let now: List = was.iter().filter(|item| **item != Value::text("label 400")).cloned().collect();
        let (before, after) = (Value::List(was), Value::List(now));
        let patch = item_patch(&before, &after).expect("two lists");
        assert_eq!(
            parts(&patch).map(|(at, before, after)| (at, before.len(), after.len())).collect::<Vec<_>>(),
            [(400, 1, 0)]
        );
        assert_eq!(apply_items(&before, &patch), after);
        // And one that shares nothing with the one before is written from its first to its last.
        let other = Value::List((0..5).map(Value::Int).collect());
        let patch = item_patch(&before, &other).expect("two lists");
        assert_eq!(
            parts(&patch).map(|(at, before, after)| (at, before.len(), after.len())).collect::<Vec<_>>(),
            [(0, 1_000, 5)]
        );
        assert_eq!(apply_items(&before, &patch), other);
    }

    // Every write of a list, by its slots or made again, gives the list after when its patch is applied to the list
    // before.
    #[test]
    fn a_patch_applied_to_the_list_before_gives_the_list_after_through_every_change() {
        let mut state = 7_u64;
        let mut draw = move |below: usize| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            usize::try_from((state >> 33) % below as u64).expect("a number")
        };
        let mut next = 0;
        let mut fresh = move || {
            next += 1;
            Value::Int(next)
        };
        for size in [0, 1, 5, 40, 300] {
            let mut list: List = (0..size).map(|_| fresh()).collect();
            for step in 0..400 {
                let was = list.clone();
                for _ in 0..=draw(3) {
                    list = match draw(6) {
                        0 => list.push(fresh()),
                        1 if !list.is_empty() => list.set(list.slot_at(draw(list.len())).expect("a slot"), fresh()),
                        2 if !list.is_empty() => list.remove(list.slot_at(draw(list.len())).expect("a slot")),
                        3 => List::from(vec![fresh()]).concat(&list),
                        4 if !list.is_empty() => list.slice(draw(list.len()), list.len()),
                        5 => list.iter().filter(|_| draw(8) > 0).cloned().collect(),
                        _ => list,
                    };
                }
                let (before, after) = (Value::List(was.clone()), Value::List(list.clone()));
                let whole = item_patch(&before, &after).expect("two lists");
                assert_eq!(apply_items(&before, &whole), after, "size {size}, step {step}: {}", whole.show());
                if let Some(slots) = list.apart_from(&was) {
                    let patch = item_patch_at(&was, &list, &slots);
                    assert_eq!(apply_items(&before, &patch), after, "size {size}, step {step}: {}", patch.show());
                }
            }
        }
    }
}
