//! A persistent B-tree: a sorted map whose every change makes a new tree that shares with the old one all it did not
//! change, so a change costs the nodes on one path, a copy costs a count, and any number of versions are kept at once,
//! as the state, a call that runs on it, and a window's copy each keep theirs. Each node knows how many entries are
//! under it, so the entry at a place is found as fast as one by its key. Every leaf is as far from the root as every
//! other, so the way to an entry is as long as the entries ask, whatever was put in and taken out before.

use std::borrow::Borrow;
use std::cmp::Ordering;
use triomphe::Arc;

/// The most entries a node holds; a node that would hold more is split in two.
const B: usize = 32;
// A node that an entry taken out leaves with so few is put together with one beside it, when the two hold together no
// more than `ROOMY`, which leaves the node room to grow before it is split again.
const FEW: usize = B / 4;
const ROOMY: usize = B * 3 / 4;

#[derive(Clone, Debug)]
enum Node<K, V> {
    Leaf { keys: Vec<K>, values: Vec<V> },
    // Each child with the least key under it and how many entries are under it and those before it.
    Branch { children: Vec<Arc<Node<K, V>>>, mins: Vec<K>, ends: Vec<usize> },
}

/// What changes the values of a tree (`Tree::change`): where it is a value nothing else holds, and by making
/// another of a value something else holds too, which keeps the one it has.
pub trait Changer<K, V> {
    /// The value changed where it is: whether it changed.
    fn own(&mut self, key: &K, value: &mut V) -> bool;
    /// The value this one becomes, and none when it stays as it is.
    fn made(&mut self, key: &K, value: &V) -> Option<V>;
}

/// A persistent sorted map.
#[derive(Clone, Debug)]
pub struct Tree<K, V> {
    root: Option<Arc<Node<K, V>>>,
    len: usize,
}

impl<K, V> Default for Tree<K, V> {
    fn default() -> Self {
        Tree { root: None, len: 0 }
    }
}

impl<K, V> Node<K, V> {
    fn count(&self) -> usize {
        match self {
            Node::Leaf { keys, .. } => keys.len(),
            Node::Branch { ends, .. } => ends.last().copied().unwrap_or_default(),
        }
    }

    fn min(&self) -> &K {
        match self {
            Node::Leaf { keys, .. } => &keys[0],
            Node::Branch { mins, .. } => &mins[0],
        }
    }

    // How many entries a leaf holds, or how many children a branch.
    fn held(&self) -> usize {
        match self {
            Node::Leaf { keys, .. } => keys.len(),
            Node::Branch { children, .. } => children.len(),
        }
    }
}

// What taking an entry out of a node made of it: nothing, when it had no such entry; nothing left, the node being as
// it was; or the node without the entry.
enum Taken {
    Absent,
    Emptied,
    Left,
}

// What a change of a node made of it: the node, and the node split off after it when it grew past `B`.
type Grown<K, V> = (Arc<Node<K, V>>, Option<Arc<Node<K, V>>>);

impl<K: Ord + Clone, V: Clone> Node<K, V> {
    // The child of a branch whose keys a key falls among: the last whose least key is not after it.
    fn child_of<Q: Ord + ?Sized>(mins: &[K], key: &Q) -> usize
    where
        K: Borrow<Q>,
    {
        // A list grows at its end, which is looked at first.
        match mins.last() {
            Some(last) if last.borrow() <= key => mins.len() - 1,
            _ => mins.partition_point(|min| min.borrow() <= key).saturating_sub(1),
        }
    }

    // The value of the key that stands as equal, by how each key stands to the one looked for.
    fn find(&self, order: impl Fn(&K) -> Ordering) -> Option<&V> {
        let mut node = self;
        loop {
            match node {
                Node::Leaf { keys, values } => return keys.binary_search_by(order).ok().map(|at| &values[at]),
                Node::Branch { children, mins, .. } => {
                    node = &children[mins.partition_point(|min| order(min).is_le()).saturating_sub(1)];
                }
            }
        }
    }

    fn nth(&self, at: usize) -> Option<(&K, &V)> {
        match self {
            Node::Leaf { keys, values } => Some((keys.get(at)?, values.get(at)?)),
            Node::Branch { children, ends, .. } => {
                let (child, before) = Self::child_at(ends, at);
                children.get(child)?.nth(at - before)
            }
        }
    }

    // The child of a branch that an entry is under, by its place there, and how many entries are before those of the child.
    fn child_at(ends: &[usize], at: usize) -> (usize, usize) {
        // Of nodes that hold as many each, as those of a list made in order do, the child is where a division says.
        let even = at / ends[0];
        let is_there =
            |child: usize| ends.get(child).is_some_and(|end| at < *end) && (child == 0 || ends[child - 1] <= at);
        let child = if is_there(even) { even } else { ends.partition_point(|end| *end <= at) };
        (child, if child == 0 { 0 } else { ends[child - 1] })
    }

    // The nodes a walk that goes on at an entry is in, from this one to its leaf, each with what it goes to next there.
    fn way_to(mut node: &Arc<Node<K, V>>, mut at: usize) -> Vec<(&Arc<Node<K, V>>, usize)> {
        let mut way = Vec::new();
        while let Node::Branch { children, ends, .. } = &**node {
            let (child, before) = Self::child_at(ends, at);
            way.push((node, child + 1));
            let Some(next) = children.get(child) else { return way };
            (node, at) = (next, at - before);
        }
        way.push((node, at));
        way
    }

    fn last(&self) -> Option<(&K, &V)> {
        match self {
            Node::Leaf { keys, values } => keys.last().zip(values.last()),
            Node::Branch { children, .. } => children.last()?.last(),
        }
    }

    // The entries from the first whose key is not before the key, in their order, given to `each` while it says to
    // go on: whether it said so of them all.
    fn each_from<Q: Ord + ?Sized>(&self, key: &Q, each: &mut impl FnMut(&K, &V) -> bool) -> bool
    where
        K: Borrow<Q>,
    {
        match self {
            Node::Leaf { keys, values } => {
                let at = keys.partition_point(|k| k.borrow() < key);
                keys[at..].iter().zip(&values[at..]).all(|(key, value)| each(key, value))
            }
            Node::Branch { children, mins, .. } => {
                children[Self::child_of(mins, key)..].iter().all(|child| child.each_from(key, each))
            }
        }
    }

    // The place among all entries of the first whose key is not before the key.
    fn rank<Q: Ord + ?Sized>(&self, key: &Q) -> usize
    where
        K: Borrow<Q>,
    {
        match self {
            Node::Leaf { keys, .. } => keys.partition_point(|k| k.borrow() < key),
            Node::Branch { children, mins, ends } => {
                let at = Self::child_of(mins, key);
                (if at == 0 { 0 } else { ends[at - 1] }) + children[at].rank(key)
            }
        }
    }

    // The entries of a node from a place to the one before another, of which there is one at least: the node itself when
    // they are all of it, and what is whole under it shared. A node as tall as the one it is a part of, so its leaves
    // stay as far down as the others'.
    fn part(node: &Arc<Node<K, V>>, from: usize, to: usize) -> Arc<Node<K, V>> {
        if from == 0 && to == node.count() {
            return Arc::clone(node);
        }
        match &**node {
            Node::Leaf { keys, values } => {
                Arc::new(Node::Leaf { keys: keys[from..to].to_vec(), values: values[from..to].to_vec() })
            }
            Node::Branch { children, mins, ends } => {
                let (first, before) = Self::child_at(ends, from);
                let (last, before_last) = Self::child_at(ends, to - 1);
                let mut children = children[first..=last].to_vec();
                children[0] = Self::part(&children[0], from - before, to.min(ends[first]) - before);
                if first < last {
                    children[last - first] = Self::part(&children[last - first], 0, to - before_last);
                }
                let mut mins = mins[first..=last].to_vec();
                mins[0] = children[0].min().clone();
                let ends = ends[first..=last].iter().map(|end| (*end).min(to) - from).collect();
                Arc::new(Node::Branch { children, mins, ends })
            }
        }
    }

    // The node with the entry put in, or its value replaced: whether it was new.
    fn insert(&self, key: K, value: V) -> (Grown<K, V>, bool) {
        match self {
            Node::Leaf { keys, values } => match keys.binary_search(&key) {
                Ok(at) => {
                    let mut values = values.clone();
                    values[at] = value;
                    ((Arc::new(Node::Leaf { keys: keys.clone(), values }), None), false)
                }
                Err(at) => {
                    // The entries copied once, with room for the one put in among them.
                    let mut grown_keys = Vec::with_capacity(keys.len() + 1);
                    grown_keys.extend_from_slice(&keys[..at]);
                    grown_keys.push(key);
                    grown_keys.extend_from_slice(&keys[at..]);
                    let mut grown_values = Vec::with_capacity(values.len() + 1);
                    grown_values.extend_from_slice(&values[..at]);
                    grown_values.push(value);
                    grown_values.extend_from_slice(&values[at..]);
                    (split_leaf(grown_keys, grown_values, at == keys.len()), true)
                }
            },
            Node::Branch { children, mins, ends } => {
                let at = Self::child_of(mins, &key);
                let ((child, sibling), added) = children[at].insert(key, value);
                let room = children.len() + usize::from(sibling.is_some());
                let mut new_children = Vec::with_capacity(room);
                let mut new_mins = Vec::with_capacity(room);
                let mut new_ends = Vec::with_capacity(room);
                new_children.extend_from_slice(&children[..at]);
                new_mins.extend_from_slice(&mins[..at]);
                new_ends.extend_from_slice(&ends[..at]);
                new_mins.push(child.min().clone());
                let last = at + 1 == children.len();
                if let Some(sibling) = sibling {
                    new_ends.push(ends[at] + usize::from(added) - sibling.count());
                    new_children.push(child);
                    new_mins.push(sibling.min().clone());
                    new_children.push(sibling);
                } else {
                    new_children.push(child);
                }
                new_children.extend_from_slice(&children[at + 1..]);
                new_mins.extend_from_slice(&mins[at + 1..]);
                new_ends.extend(ends[at..].iter().map(|end| end + usize::from(added)));
                (split_branch(new_children, new_mins, new_ends, last), added)
            }
        }
    }

    // The entry put in where the node is, or its value replaced: whether it was new, and the node split off after this
    // one when it grew past `B`. A node nothing else holds is changed as it is, and one that is shared is made again.
    fn put(node: &mut Arc<Node<K, V>>, key: K, value: V) -> (Option<Arc<Node<K, V>>>, bool) {
        let Some(own) = Arc::get_mut(node) else {
            let ((made, sibling), added) = node.insert(key, value);
            *node = made;
            return (sibling, added);
        };
        match own {
            Node::Leaf { keys, values } => {
                // A list grows at its end, which is looked at first.
                let found = if keys.last().is_some_and(|last| *last < key) {
                    Err(keys.len())
                } else {
                    keys.binary_search(&key)
                };
                match found {
                    Ok(at) => {
                        values[at] = value;
                        (None, false)
                    }
                    Err(at) => {
                        let at_end = at == keys.len();
                        keys.insert(at, key);
                        values.insert(at, value);
                        if keys.len() <= B {
                            return (None, true);
                        }
                        let (made, sibling) = split_leaf(std::mem::take(keys), std::mem::take(values), at_end);
                        *node = made;
                        (sibling, true)
                    }
                }
            }
            Node::Branch { children, mins, ends } => {
                let at = Self::child_of(mins, &key);
                let (sibling, added) = Self::put(&mut children[at], key, value);
                if at == 0 {
                    mins[0] = children[0].min().clone();
                }
                if added {
                    ends[at..].iter_mut().for_each(|end| *end += 1);
                }
                let Some(sibling) = sibling else { return (None, added) };
                let last = at + 1 == children.len();
                ends.insert(at, ends[at] - sibling.count());
                mins.insert(at + 1, sibling.min().clone());
                children.insert(at + 1, sibling);
                if children.len() <= B {
                    return (None, added);
                }
                let (made, sibling) =
                    split_branch(std::mem::take(children), std::mem::take(mins), std::mem::take(ends), last);
                *node = made;
                (sibling, added)
            }
        }
    }

    // The entry of the key taken out of where the node is. A node nothing else holds is changed as it is, and one that
    // is shared is made again, what it holds shared still: so it is first asked whether it holds the key at all, once,
    // after which `known` says so to the nodes under it.
    fn take<Q: Ord + ?Sized>(node: &mut Arc<Node<K, V>>, key: &Q, mut known: bool) -> Taken
    where
        K: Borrow<Q>,
    {
        if !known && Arc::get_mut(node).is_none() {
            if node.find(|held| held.borrow().cmp(key)).is_none() {
                return Taken::Absent;
            }
            known = true;
        }
        match node.as_ref() {
            Node::Leaf { keys, .. } if keys.len() == 1 => {
                return if keys[0].borrow() == key { Taken::Emptied } else { Taken::Absent };
            }
            _ => {}
        }
        match Arc::make_mut(node) {
            Node::Leaf { keys, values } => {
                let Ok(at) = keys.binary_search_by(|held| held.borrow().cmp(key)) else { return Taken::Absent };
                keys.remove(at);
                values.remove(at);
                Taken::Left
            }
            Node::Branch { children, mins, ends } => {
                let at = Self::child_of(mins, key);
                let emptied = match Self::take(&mut children[at], key, known) {
                    Taken::Absent => return Taken::Absent,
                    Taken::Emptied if children.len() == 1 => return Taken::Emptied,
                    taken => matches!(taken, Taken::Emptied),
                };
                // One entry less under each from there.
                ends[at..].iter_mut().for_each(|end| *end -= 1);
                if emptied {
                    children.remove(at);
                    mins.remove(at);
                    ends.remove(at);
                    return Taken::Left;
                }
                if mins[at] != *children[at].min() {
                    mins[at] = children[at].min().clone();
                }
                // A child left with few is put together with one beside it, so a tree that empties is not left with
                // a node for each few entries, and one that holds a single child goes when there is room.
                if let Some(first) = Self::beside(children, at) {
                    children[first] = Arc::new(children[first].both(&children[first + 1]));
                    children.remove(first + 1);
                    mins.remove(first + 1);
                    ends.remove(first);
                }
                Taken::Left
            }
        }
    }

    // The entries of these keys taken out of where the node is, the keys in their order and each once: how many of
    // them it had. The node is gone down once, whatever number of the keys are under it, and put right once: a child
    // left empty goes, and one left with few is put together with one beside it, as `take` does after each. A node
    // left empty is for whoever holds it to take away. One something else holds too is made again first, when it
    // holds one of the keys, and is left as it is when it holds none.
    fn take_each(node: &mut Arc<Node<K, V>>, keys: &[K]) -> usize {
        if Arc::get_mut(node).is_none() && !keys.iter().any(|key| node.find(|held| held.cmp(key)).is_some()) {
            return 0;
        }
        match Arc::make_mut(node) {
            Node::Leaf { keys: held, values } => {
                // From the last of them, so an entry taken moves none that is still to be found: a leaf of many
                // entries that holds few of the keys costs those few.
                let (before, mut end) = (held.len(), held.len());
                for key in keys.iter().rev() {
                    end = match held[..end].binary_search(key) {
                        Ok(at) => {
                            held.remove(at);
                            values.remove(at);
                            at
                        }
                        Err(at) => at,
                    };
                }
                before - held.len()
            }
            Node::Branch { children, mins, ends } => {
                let (mut rest, mut taken) = (keys, 0);
                for at in 0..children.len() {
                    let mine = Self::keys_under(mins, at, &mut rest);
                    let had = if mine.is_empty() { 0 } else { Self::take_each(&mut children[at], mine) };
                    if had == 0 {
                        continue;
                    }
                    taken += had;
                    if children[at].held() > 0 && mins[at] != *children[at].min() {
                        mins[at] = children[at].min().clone();
                    }
                }
                if taken == 0 {
                    return 0;
                }
                for at in (0..children.len()).rev() {
                    if children[at].held() == 0 {
                        children.remove(at);
                        mins.remove(at);
                    }
                }
                let mut at = 0;
                while at < children.len() {
                    // What two make together may be few still, and is looked at again.
                    let Some(first) = Self::beside(children, at) else {
                        at += 1;
                        continue;
                    };
                    children[first] = Arc::new(children[first].both(&children[first + 1]));
                    children.remove(first + 1);
                    mins.remove(first + 1);
                    at = first;
                }
                let mut before = 0;
                ends.clear();
                ends.extend(children.iter().map(|child| {
                    before += child.count();
                    before
                }));
                taken
            }
        }
    }

    // The keys under the child at a place of a branch, split off those still to be given out, the keys in their
    // order: the ones before the least key of the next child.
    fn keys_under<'k>(mins: &[K], at: usize, rest: &mut &'k [K]) -> &'k [K] {
        let under = mins.get(at + 1).map_or(rest.len(), |next| rest.partition_point(|key| key < next));
        let (held, after) = rest.split_at(under);
        *rest = after;
        held
    }

    // The values of these keys given to `change`, the keys in their order and each once, or every value when no keys
    // are given: whether one changed. A node nothing else holds has its values changed where they are. One that is
    // shared is made again when a value under it changes (`made`), and is left as it is otherwise. Only the nodes on
    // the way to a key are gone into. No key changes, so what a branch says of its children stays.
    fn change(node: &mut Arc<Node<K, V>>, keys: Option<&[K]>, change: &mut impl Changer<K, V>) -> bool {
        let Some(own) = Arc::get_mut(node) else {
            let made = node.made(keys, change);
            return made.map(|made| *node = made).is_some();
        };
        let mut any = false;
        match (own, keys) {
            (Node::Leaf { keys: held, values }, None) => {
                held.iter().zip(values).for_each(|(key, value)| any |= change.own(key, value));
            }
            (Node::Leaf { keys: held, values }, Some(keys)) => {
                Self::each_held(held, keys, |at| any |= change.own(&held[at], &mut values[at]));
            }
            (Node::Branch { children, .. }, None) => {
                for child in children.iter_mut() {
                    any |= Self::change(child, None, change);
                }
            }
            (Node::Branch { children, mins, .. }, Some(mut rest)) => {
                for (at, child) in children.iter_mut().enumerate() {
                    let mine = Self::keys_under(mins, at, &mut rest);
                    any |= !mine.is_empty() && Self::change(child, Some(mine), change);
                }
            }
        }
        any
    }

    // The node made of this one with the values `change` makes of those of these keys, or of every value when no
    // keys are given, and none when it makes none: it shares with this one every node under it that no value changes
    // in, and this one keeps what it holds.
    fn made(&self, keys: Option<&[K]>, change: &mut impl Changer<K, V>) -> Option<Arc<Node<K, V>>> {
        match self {
            Node::Leaf { keys: held, values } => {
                let mut made: Option<Vec<V>> = None;
                let mut one = |at: usize| {
                    if let Some(next) = change.made(&held[at], &values[at]) {
                        made.get_or_insert_with(|| values.clone())[at] = next;
                    }
                };
                match keys {
                    Some(keys) => Self::each_held(held, keys, one),
                    None => (0..held.len()).for_each(&mut one),
                }
                made.map(|values| Arc::new(Node::Leaf { keys: held.clone(), values }))
            }
            Node::Branch { children, mins, ends } => {
                let mut made: Option<Vec<Arc<Node<K, V>>>> = None;
                let mut rest = keys;
                for (at, child) in children.iter().enumerate() {
                    let mine = rest.as_mut().map(|rest| Self::keys_under(mins, at, rest));
                    if mine.is_some_and(<[K]>::is_empty) {
                        continue;
                    }
                    if let Some(next) = child.made(mine, change) {
                        made.get_or_insert_with(|| children.clone())[at] = next;
                    }
                }
                made.map(|children| Arc::new(Node::Branch { children, mins: mins.clone(), ends: ends.clone() }))
            }
        }
    }

    // Where each of these keys is among those a leaf holds, both in their order, given to `each`: a key the leaf has
    // not is passed over.
    fn each_held(held: &[K], keys: &[K], mut each: impl FnMut(usize)) {
        let mut from = 0;
        for key in keys {
            match held[from..].binary_search(key) {
                Ok(at) => {
                    each(from + at);
                    from += at + 1;
                }
                Err(at) => from += at,
            }
        }
    }

    fn beside(children: &[Arc<Node<K, V>>], at: usize) -> Option<usize> {
        let held = children[at].held();
        if held > FEW {
            return None;
        }
        let fits = |other: usize| children.get(other).is_some_and(|other| other.held() + held <= ROOMY);
        if at > 0 && fits(at - 1) { Some(at - 1) } else { fits(at + 1).then_some(at) }
    }

    // A node and the one after it, of the same height, as one.
    fn both(&self, after: &Node<K, V>) -> Node<K, V> {
        match (self, after) {
            (Node::Leaf { keys, values }, Node::Leaf { keys: more_keys, values: more_values }) => Node::Leaf {
                keys: keys.iter().chain(more_keys).cloned().collect(),
                values: values.iter().chain(more_values).cloned().collect(),
            },
            (
                Node::Branch { children, mins, ends },
                Node::Branch { children: more, mins: more_mins, ends: more_ends },
            ) => {
                let before = self.count();
                Node::Branch {
                    children: children.iter().chain(more).cloned().collect(),
                    mins: mins.iter().chain(more_mins).cloned().collect(),
                    ends: ends.iter().copied().chain(more_ends.iter().map(|end| end + before)).collect(),
                }
            }
            _ => unreachable!("two nodes of one height"),
        }
    }

    // How many branches are on the way from a node to a leaf, which is as long by any child.
    fn tall(&self) -> usize {
        let mut node = self;
        let mut tall = 0;
        while let Node::Branch { children, .. } = node {
            node = &children[0];
            tall += 1;
        }
        tall
    }

    // A node and then another, whose every key comes after every key of the first, each given with how tall it is: the
    // taller is gone down, by the side where the two meet, to where the other is as tall, and from there the two are
    // put together level by level, two nodes that fit in one made one, so what is cut in two and joined again is as it
    // was. The node, as tall as the taller, and the one split off after it when the two do not fit in one.
    fn joined(left: &Arc<Node<K, V>>, tall: usize, right: &Arc<Node<K, V>>, right_tall: usize) -> Grown<K, V> {
        match (&**left, &**right) {
            (Node::Branch { children, .. }, _) if tall > right_tall => {
                let last = children.len() - 1;
                let (child, sibling) = Self::joined(&children[last], tall - 1, right, right_tall);
                over(children[..last].iter().cloned().chain([child]).chain(sibling).collect())
            }
            (_, Node::Branch { children, .. }) if tall < right_tall => {
                let (child, sibling) = Self::joined(left, tall, &children[0], right_tall - 1);
                over([child].into_iter().chain(sibling).chain(children[1..].iter().cloned()).collect())
            }
            (Node::Branch { children, .. }, Node::Branch { children: after, .. }) => {
                let last = children.len() - 1;
                let (child, sibling) = Self::joined(&children[last], tall - 1, &after[0], right_tall - 1);
                let before = children[..last].iter().cloned();
                over(before.chain([child]).chain(sibling).chain(after[1..].iter().cloned()).collect())
            }
            (Node::Leaf { keys, .. }, Node::Leaf { keys: more, .. }) if keys.len() + more.len() <= B => {
                (Arc::new(left.both(right)), None)
            }
            _ => (Arc::clone(left), Some(Arc::clone(right))),
        }
    }
}

// A branch over children in their order, split in two when they are more than `B`.
fn over<K: Clone, V: Clone>(children: Vec<Arc<Node<K, V>>>) -> Grown<K, V> {
    let mins = children.iter().map(|child| child.min().clone()).collect();
    let mut before = 0;
    let ends = children
        .iter()
        .map(|child| {
            before += child.count();
            before
        })
        .collect();
    split_branch(children, mins, ends, false)
}

// A leaf, split in two when it holds more than `B`: a leaf that grew at its end, as a list does, keeps `B` and gives one
// away, so lists built one row after another fill their nodes; one that grew inside, as an index does, splits in half,
// so the next entries put in it find room.
fn split_leaf<K: Clone, V: Clone>(mut keys: Vec<K>, mut values: Vec<V>, at_end: bool) -> Grown<K, V> {
    if keys.len() <= B {
        return (Arc::new(Node::Leaf { keys, values }), None);
    }
    let at = if at_end { B } else { keys.len() / 2 };
    let right_keys = keys.split_off(at);
    let right_values = values.split_off(at);
    (Arc::new(Node::Leaf { keys, values }), Some(Arc::new(Node::Leaf { keys: right_keys, values: right_values })))
}

fn split_branch<K: Clone, V: Clone>(
    mut children: Vec<Arc<Node<K, V>>>,
    mut mins: Vec<K>,
    mut ends: Vec<usize>,
    at_end: bool,
) -> Grown<K, V> {
    if children.len() <= B {
        return (Arc::new(Node::Branch { children, mins, ends }), None);
    }
    let at = if at_end { B } else { children.len() / 2 };
    let before = ends[at - 1];
    let after = ends.split_off(at).into_iter().map(|end| end - before).collect();
    let right = Node::Branch { children: children.split_off(at), mins: mins.split_off(at), ends: after };
    (Arc::new(Node::Branch { children, mins, ends }), Some(Arc::new(right)))
}

// The node that holds what a node does with the fewest branches over it: a branch of one child is that child, at the
// root, where it makes every way one shorter.
fn lowered<K, V>(mut node: Arc<Node<K, V>>) -> Arc<Node<K, V>> {
    loop {
        let only = match &*node {
            Node::Branch { children, .. } if children.len() == 1 => Arc::clone(&children[0]),
            _ => return node,
        };
        node = only;
    }
}

// The root over a node and the one split off after it, when there is one.
fn rooted<K: Clone, V>(node: Arc<Node<K, V>>, sibling: Option<Arc<Node<K, V>>>) -> Arc<Node<K, V>> {
    let Some(sibling) = sibling else { return node };
    Arc::new(Node::Branch {
        mins: vec![node.min().clone(), sibling.min().clone()],
        ends: vec![node.count(), node.count() + sibling.count()],
        children: vec![node, sibling],
    })
}

impl<K: Ord + Clone, V: Clone> Tree<K, V> {
    /// An empty tree.
    #[must_use]
    pub fn new() -> Tree<K, V> {
        Tree::default()
    }

    /// A tree of entries given in the order of their keys, each key once, made in one pass with its nodes full.
    #[must_use]
    pub fn from_sorted(entries: impl IntoIterator<Item = (K, V)>) -> Tree<K, V> {
        let entries = entries.into_iter();
        // A short list is made with room for what it holds, and a long one a node at a time.
        let first = entries.size_hint().0.min(B);
        let mut level: Vec<Arc<Node<K, V>>> = Vec::new();
        let mut keys = Vec::with_capacity(first);
        let mut values = Vec::with_capacity(first);
        let mut len = 0;
        for (key, value) in entries {
            keys.push(key);
            values.push(value);
            len += 1;
            if keys.len() == B {
                level.push(Arc::new(Node::Leaf {
                    keys: std::mem::replace(&mut keys, Vec::with_capacity(B)),
                    values: std::mem::replace(&mut values, Vec::with_capacity(B)),
                }));
            }
        }
        if !keys.is_empty() {
            level.push(Arc::new(Node::Leaf { keys, values }));
        }
        while level.len() > 1 {
            level = level
                .chunks(B)
                .map(|chunk| {
                    Arc::new(Node::Branch {
                        mins: chunk.iter().map(|child| child.min().clone()).collect(),
                        ends: chunk
                            .iter()
                            .scan(0, |before, child| {
                                *before += child.count();
                                Some(*before)
                            })
                            .collect(),
                        children: chunk.to_vec(),
                    })
                })
                .collect();
        }
        Tree { root: level.pop(), len }
    }

    /// How many entries it has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Whether it has none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The value of a key.
    #[must_use]
    pub fn get<Q: Ord + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        self.find(|held| held.borrow().cmp(key))
    }

    /// The value of the key that stands as equal, by how each key stands to the one looked for, in the order of the keys.
    #[must_use]
    pub fn find(&self, order: impl Fn(&K) -> Ordering) -> Option<&V> {
        self.root.as_ref()?.find(order)
    }

    /// The entries from the first whose key is not before the key, in their order, given to `each` while it says to
    /// go on.
    pub fn each_from<Q: Ord + ?Sized>(&self, key: &Q, mut each: impl FnMut(&K, &V) -> bool)
    where
        K: Borrow<Q>,
    {
        if let Some(root) = &self.root {
            root.each_from(key, &mut each);
        }
    }

    /// The entry at a place, counting from the least key.
    #[must_use]
    pub fn nth(&self, at: usize) -> Option<(&K, &V)> {
        self.root.as_ref()?.nth(at)
    }

    /// The place of the first entry whose key is not before the key.
    #[must_use]
    pub fn rank<Q: Ord + ?Sized>(&self, key: &Q) -> usize
    where
        K: Borrow<Q>,
    {
        self.root.as_ref().map_or(0, |root| root.rank(key))
    }

    /// The entry with the greatest key.
    #[must_use]
    pub fn last(&self) -> Option<(&K, &V)> {
        self.root.as_ref()?.last()
    }

    /// The tree with the entry put in, or its value replaced.
    #[must_use]
    pub fn insert(&self, key: K, value: V) -> Tree<K, V> {
        let Some(root) = &self.root else {
            return Tree { root: Some(Arc::new(Node::Leaf { keys: vec![key], values: vec![value] })), len: 1 };
        };
        let ((node, sibling), added) = root.insert(key, value);
        Tree { root: Some(rooted(node, sibling)), len: self.len + usize::from(added) }
    }

    /// The entry put in this tree, or its value replaced, as `insert` makes a tree with it: the nodes nothing else
    /// holds are changed where they are, so a tree built one entry after another copies nothing.
    pub fn put(&mut self, key: K, value: V) {
        let Some(mut root) = self.root.take() else {
            *self = self.insert(key, value);
            return;
        };
        let (sibling, added) = Node::put(&mut root, key, value);
        self.root = Some(rooted(root, sibling));
        self.len += usize::from(added);
    }

    /// The tree without the entry of the key; itself when it has none.
    #[must_use]
    pub fn remove<Q: Ord + ?Sized>(&self, key: &Q) -> Tree<K, V>
    where
        K: Borrow<Q>,
    {
        let mut tree = self.clone();
        tree.take(key);
        tree
    }

    /// The entry of the key taken out of this tree, as `remove` makes a tree without it, and whether it had one: the
    /// nodes nothing else holds are changed where they are, so a tree emptied one entry after another copies each
    /// node another tree shares with it once, and none of its own.
    pub fn take<Q: Ord + ?Sized>(&mut self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        let Some(mut root) = self.root.take() else { return false };
        let taken = Node::take(&mut root, key, false);
        match taken {
            Taken::Absent => self.root = Some(root),
            Taken::Emptied => self.len = 0,
            Taken::Left => {
                self.root = Some(lowered(root));
                self.len -= 1;
            }
        }
        !matches!(taken, Taken::Absent)
    }

    /// The entries of these keys taken out of this tree, the keys given in their order and each once, and how many
    /// of them it had: the tree is gone down once, whatever number they are, where taking them one at a time goes
    /// down it for each.
    pub fn take_each(&mut self, keys: &[K]) -> usize {
        debug_assert!(keys.windows(2).all(|two| two[0] < two[1]), "the keys in their order, each once");
        if keys.is_empty() {
            return 0;
        }
        let Some(mut root) = self.root.take() else { return 0 };
        let taken = Node::take_each(&mut root, keys);
        self.len -= taken;
        self.root = (root.held() > 0).then(|| lowered(root));
        taken
    }

    /// The values of these keys given to `change`, each with its key, or every value when no keys are given: whether
    /// one changed. The keys are given in their order and each once, and the tree is gone down once for them all,
    /// through the nodes on the way to them and no other: a key the tree has not is passed over. The values of the
    /// nodes nothing else holds are changed where they are. A node another tree shares is made again once, when a
    /// value in it changes, so the other tree keeps what it had, and the nodes no value changes in stay shared.
    pub fn change(&mut self, keys: Option<&[K]>, change: &mut impl Changer<K, V>) -> bool {
        debug_assert!(keys.is_none_or(|keys| keys.is_sorted_by(|one, next| one < next)), "keys in order, each once");
        self.root.as_mut().is_some_and(|root| Node::change(root, keys, change))
    }

    /// The entries from a place to the one before another, of those that are there: a tree that shares with this one all
    /// but the nodes the two places are in.
    #[must_use]
    pub fn slice(&self, from: usize, to: usize) -> Tree<K, V> {
        let to = to.min(self.len);
        let Some(mut node) = self.root.as_ref().filter(|_| from < to) else { return Tree::default() };
        // The root of the part is the lowest node that holds all of it.
        let (mut from, mut to) = (from, to);
        while let Node::Branch { children, ends, .. } = &**node {
            let (first, before) = Node::<K, V>::child_at(ends, from);
            if to > ends[first] {
                break;
            }
            (node, from, to) = (&children[first], from - before, to - before);
        }
        Tree { root: Some(Node::part(node, from, to)), len: to - from }
    }

    /// This tree and then another, whose every key comes after every key of this one: a tree that shares with the two
    /// all but the nodes where they meet, so it costs the way down to there and not the entries of either.
    #[must_use]
    pub fn join(&self, other: &Tree<K, V>) -> Tree<K, V> {
        let (Some(left), Some(right)) = (&self.root, &other.root) else {
            return if self.root.is_some() { self.clone() } else { other.clone() };
        };
        debug_assert!(self.last().map(|(key, _)| key) < other.nth(0).map(|(key, _)| key));
        let (node, sibling) = Node::joined(left, left.tall(), right, right.tall());
        Tree { root: Some(rooted(node, sibling)), len: self.len + other.len }
    }

    /// The entries in the order of their keys.
    #[must_use]
    pub fn iter(&self) -> Iter<'_, K, V> {
        Iter { stack: self.root.iter().map(|root| (&**root, 0)).collect(), left: self.len }
    }

    /// The entries from the one at a place on, at the cost of finding it and not of those before it.
    #[must_use]
    pub fn iter_from(&self, at: usize) -> Iter<'_, K, V> {
        let way = self.root.iter().flat_map(|root| Node::way_to(root, at));
        Iter { stack: way.map(|(node, next)| (&**node, next)).collect(), left: self.len.saturating_sub(at) }
    }

    /// The values in the order of their keys, a leaf's at a time: a loop over each runs as fast as over a slice.
    #[must_use]
    pub fn leaves(&self) -> Leaves<'_, K, V> {
        Leaves { stack: self.root.iter().map(|root| (&**root, 0)).collect() }
    }

    /// Whether two trees are the same nodes, which makes them equal without reading them.
    #[must_use]
    pub fn same(&self, other: &Tree<K, V>) -> bool {
        match (&self.root, &other.root) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        }
    }
}

/// An entry that differs between two versions of a tree: its key, and what it was and is, none where it was not there.
pub type Change<K, V> = (K, Option<V>, Option<V>);

// What is left to compare of a version of a tree: whole nodes, and a leaf from one of its entries on.
struct Rest<'a, K, V>(Vec<(&'a Arc<Node<K, V>>, usize)>);

impl<'a, K: Ord + Clone, V: Clone> Rest<'a, K, V> {
    // The least key left.
    fn min(&self) -> Option<&'a K> {
        self.0.last().map(|(node, from)| match &***node {
            Node::Leaf { keys, .. } => &keys[*from],
            Node::Branch { mins, .. } => &mins[0],
        })
    }

    // The keys and the values of the first of what is left, and the values of the first of what is left of another,
    // when the two are whole leaves of the same keys.
    fn beside(&self, other: &Rest<'a, K, V>) -> Option<(&'a [K], &'a [V], &'a [V])> {
        let (&(a, 0), &(b, 0)) = (self.0.last()?, other.0.last()?) else { return None };
        let (Node::Leaf { keys, values: held }, Node::Leaf { keys: others, values }) = (&**a, &**b) else {
            return None;
        };
        (keys == others).then_some((keys, held, values))
    }

    // The first of what is left made of its children, when it is a branch.
    fn open(&mut self) -> bool {
        let Some((node, _)) = self.0.last() else { return false };
        let Node::Branch { children, .. } = &***node else { return false };
        self.0.pop();
        self.0.extend(children.iter().rev().map(|child| (child, 0)));
        true
    }

    // The entry of the least key, taken: what is left begins with a leaf.
    fn take(&mut self) -> Option<(&'a K, &'a V)> {
        let (node, from) = self.0.last_mut()?;
        let Node::Leaf { keys, values } = &***node else { return None };
        let entry = (&keys[*from], &values[*from]);
        *from += 1;
        if *from == keys.len() {
            self.0.pop();
        }
        Some(entry)
    }
}

impl<K: Ord + Clone, V: Clone> Tree<K, V> {
    /// Each entry that differs from an earlier version of this tree, in the order of their keys, given to `found` with
    /// what it was and what it is, none where it was not there: found through the nodes the two do not share, so the
    /// walk costs what changed and not what there is, and copies nothing. Two entries of one key differ when `same`
    /// says so of their values. The walk ends where `found` says to stop, and says whether it went to the end. Two
    /// leaves of the same keys, as one a value was written in is beside the one it was made from, are read side by
    /// side, which is most of what a write leaves to read.
    pub fn differs_from<'a>(
        &'a self,
        earlier: &'a Tree<K, V>,
        same: impl Fn(&V, &V) -> bool,
        mut found: impl FnMut(&'a K, Option<&'a V>, Option<&'a V>) -> bool,
    ) -> bool {
        let mut was = Rest(earlier.root.iter().map(|root| (root, 0)).collect());
        let mut now = Rest(self.root.iter().map(|root| (root, 0)).collect());
        loop {
            let order = match (was.min(), now.min()) {
                (None, None) => return true,
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (Some(a), Some(b)) => a.cmp(b),
            };
            let goes_on = match order {
                Ordering::Equal => {
                    let shared = match (was.0.last(), now.0.last()) {
                        (Some((a, from)), Some((b, other))) => Arc::ptr_eq(a, b) && from == other,
                        _ => false,
                    };
                    if shared {
                        was.0.pop();
                        now.0.pop();
                        true
                    } else if let Some((keys, held, values)) = was.beside(&now) {
                        was.0.pop();
                        now.0.pop();
                        let mut pairs = keys.iter().zip(held).zip(values);
                        pairs.all(|((key, a), b)| same(a, b) || found(key, Some(a), Some(b)))
                    } else if !(was.open() | now.open())
                        && let (Some((key, a)), Some((_, b))) = (was.take(), now.take())
                    {
                        same(a, b) || found(key, Some(a), Some(b))
                    } else {
                        true
                    }
                }
                Ordering::Less => was.open() || was.take().is_none_or(|(key, a)| found(key, Some(a), None)),
                Ordering::Greater => now.open() || now.take().is_none_or(|(key, b)| found(key, None, Some(b))),
            };
            if !goes_on {
                return false;
            }
        }
    }

    /// The entries that differ from an earlier version of this tree, as `differs_from` finds them, each with what it
    /// was and what it is: none when there are more than `most`.
    pub fn changes_from(
        &self,
        earlier: &Tree<K, V>,
        most: usize,
        same: impl Fn(&V, &V) -> bool,
    ) -> Option<Vec<Change<K, V>>> {
        let mut out: Vec<Change<K, V>> = Vec::new();
        let whole = self.differs_from(earlier, same, |key, was, now| {
            let room = out.len() < most;
            if room {
                out.push((key.clone(), was.cloned(), now.cloned()));
            }
            room
        });
        whole.then_some(out)
    }
}

/// The values of a tree, in the order of their keys, read by a walk that holds the tree it walks, so it may be kept
/// while the tree it came from is changed or let go of.
pub struct Cursor<K, V> {
    // The leaf the walk is in, and how many of its values it came to.
    leaf: Option<Arc<Node<K, V>>>,
    at: usize,
    // The nodes around it, each with the child to go to next.
    stack: Vec<(Arc<Node<K, V>>, usize)>,
}

impl<K: Ord + Clone, V: Clone> Tree<K, V> {
    /// A walk of the values, holding the tree.
    #[must_use]
    pub fn cursor(&self) -> Cursor<K, V> {
        Cursor { leaf: None, at: 0, stack: self.root.iter().map(|root| (Arc::clone(root), 0)).collect() }
    }
}

impl<K: Ord + Clone, V: Clone> Cursor<K, V> {
    /// A walk that has not begun put past so many of its values, at the cost of finding the one after them.
    pub fn skip(&mut self, many: usize) {
        let Some((root, _)) = self.stack.pop() else { return };
        self.stack = Node::way_to(&root, many).into_iter().map(|(node, next)| (Arc::clone(node), next)).collect();
        if let Some((leaf, at)) = self.stack.pop_if(|(node, _)| matches!(**node, Node::Leaf { .. })) {
            (self.leaf, self.at) = (Some(leaf), at);
        }
    }
}

impl<V: Clone> Tree<u64, V> {
    /// The values of a vector, numbered from `first`, each so far after the one before: a short one is the vector
    /// itself, kept as a leaf, with no copy of what it holds.
    #[must_use]
    pub fn from_vec(values: Vec<V>, first: u64, step: u64) -> Tree<u64, V> {
        let numbers = (0..).map(|at| first + at * step);
        if values.len() > B {
            return Tree::from_sorted(numbers.zip(values));
        }
        if values.is_empty() {
            return Tree::default();
        }
        let len = values.len();
        Tree { root: Some(Arc::new(Node::Leaf { keys: numbers.take(len).collect(), values })), len }
    }
}

impl<K, V> Cursor<K, V> {
    /// On to the next value, the first the first time: whether there is one. `ahead` is given the values of each leaf as
    /// the walk comes to it.
    #[inline]
    pub fn advance(&mut self, ahead: impl Fn(&[V])) -> bool {
        self.at += 1;
        self.current().is_some() || self.next_leaf(ahead)
    }

    // On to the first value of the next leaf.
    #[inline(never)]
    fn next_leaf(&mut self, ahead: impl Fn(&[V])) -> bool {
        self.leaf = None;
        while let Some((node, next)) = self.stack.last_mut() {
            let child = match &**node {
                Node::Leaf { values, .. } => {
                    ahead(values);
                    self.leaf = self.stack.pop().map(|(leaf, _)| leaf);
                    self.at = 1;
                    return true;
                }
                Node::Branch { children, .. } => children.get(*next).cloned(),
            };
            *next += 1;
            match child {
                Some(child) => self.stack.push((child, 0)),
                None => {
                    self.stack.pop();
                }
            }
        }
        false
    }

    /// The value the walk is at, where the tree keeps it: none before the first and after the last.
    #[must_use]
    #[inline]
    pub fn current(&self) -> Option<&V> {
        let Node::Leaf { values, .. } = &**self.leaf.as_ref()? else { return None };
        values.get(self.at.wrapping_sub(1))
    }
}

impl<'a, K: Ord + Clone, V: Clone> IntoIterator for &'a Tree<K, V> {
    type Item = (&'a K, &'a V);
    type IntoIter = Iter<'a, K, V>;

    fn into_iter(self) -> Iter<'a, K, V> {
        self.iter()
    }
}

/// The entries of a tree, in the order of their keys.
pub struct Iter<'a, K, V> {
    stack: Vec<(&'a Node<K, V>, usize)>,
    left: usize,
}

impl<'a, K, V> Iterator for Iter<'a, K, V> {
    type Item = (&'a K, &'a V);

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let (node, at) = self.stack.last_mut()?;
            match node {
                Node::Leaf { keys, values } => {
                    if *at < keys.len() {
                        let item = (&keys[*at], &values[*at]);
                        *at += 1;
                        self.left -= 1;
                        return Some(item);
                    }
                    self.stack.pop();
                }
                Node::Branch { children, .. } => {
                    if *at < children.len() {
                        let child = &*children[*at];
                        *at += 1;
                        self.stack.push((child, 0));
                    } else {
                        self.stack.pop();
                    }
                }
            }
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (self.left, Some(self.left))
    }
}

impl<K, V> ExactSizeIterator for Iter<'_, K, V> {}

/// The values of a tree in the order of their keys, the values of a leaf at a time.
pub struct Leaves<'a, K, V> {
    stack: Vec<(&'a Node<K, V>, usize)>,
}

impl<'a, K, V> Iterator for Leaves<'a, K, V> {
    type Item = &'a [V];

    fn next(&mut self) -> Option<&'a [V]> {
        loop {
            let (node, at) = self.stack.last_mut()?;
            match node {
                Node::Leaf { values, .. } => {
                    self.stack.pop();
                    return Some(values);
                }
                Node::Branch { children, .. } => {
                    if let Some(child) = children.get(*at) {
                        *at += 1;
                        self.stack.push((child, 0));
                    } else {
                        self.stack.pop();
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, B, Changer, Node, Tree};
    use std::collections::BTreeMap;

    // How many branches are over the leaves of a tree and how many leaves it has, having seen that every leaf is as
    // far down as every other, that no node is empty or holds more than it may, that each branch says of each child
    // its least key and the entries up to it, and that no root has one child alone.
    fn shape(tree: &Tree<u64, u64>) -> (usize, usize) {
        fn of(node: &Node<u64, u64>) -> (usize, usize) {
            match node {
                Node::Leaf { keys, values } => {
                    assert!(!keys.is_empty() && keys.len() <= B && keys.len() == values.len() && keys.is_sorted());
                    (0, 1)
                }
                Node::Branch { children, mins, ends } => {
                    assert!(!children.is_empty() && children.len() <= B);
                    let (mut before, mut leaves, mut tall) = (0, 0, None);
                    for (at, child) in children.iter().enumerate() {
                        before += child.count();
                        assert_eq!((child.min(), before), (&mins[at], ends[at]));
                        let (under, more) = of(child);
                        assert_eq!(*tall.get_or_insert(under), under, "leaves at two depths");
                        leaves += more;
                    }
                    (tall.expect("a child") + 1, leaves)
                }
            }
        }
        let Some(root) = &tree.root else { return (0, 0) };
        assert!(root.held() > 1 || matches!(**root, Node::Leaf { .. }), "a root of one child");
        assert_eq!(root.count(), tree.len());
        of(root)
    }

    // What adds to the values `asked` names, and how many it changed where they were and how many it made again.
    struct Adds<'a> {
        asked: &'a dyn Fn(u64) -> bool,
        by: u64,
        own: usize,
        made: usize,
    }
    impl Changer<u64, u64> for Adds<'_> {
        fn own(&mut self, key: &u64, value: &mut u64) -> bool {
            let any = (self.asked)(*key);
            if any {
                *value += self.by;
                self.own += 1;
            }
            any
        }
        fn made(&mut self, key: &u64, value: &u64) -> Option<u64> {
            (self.asked)(*key).then(|| {
                self.made += 1;
                value + self.by
            })
        }
    }

    // The nodes of a tree, each by where it is in memory.
    fn nodes(tree: &Tree<u64, u64>) -> Vec<*const Node<u64, u64>> {
        fn of(node: &Arc<Node<u64, u64>>, out: &mut Vec<*const Node<u64, u64>>) {
            out.push(Arc::as_ptr(node));
            if let Node::Branch { children, .. } = &**node {
                for child in children {
                    of(child, out);
                }
            }
        }
        let mut out = Vec::new();
        tree.root.iter().for_each(|root| of(root, &mut out));
        out
    }

    // Numbers from a seed, the same each run.
    fn numbers(seed: u64) -> impl FnMut(u64) -> u64 {
        let mut state = seed;
        move |below| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        }
    }

    #[test]
    fn the_leaves_of_a_tree_are_its_values_in_order() {
        let mut draw = numbers(3);
        let mut tree: Tree<u64, u64> = Tree::new();
        for _ in 0..5_000 {
            let key = draw(4_000);
            tree = if draw(4) == 0 { tree.remove(&key) } else { tree.insert(key, key * 2) };
            if draw(50) == 0 {
                let read: Vec<u64> = tree.leaves().flatten().copied().collect();
                assert_eq!(read, tree.iter().map(|(_, value)| *value).collect::<Vec<_>>());
            }
        }
        assert_eq!(Tree::<u64, u64>::new().leaves().count(), 0);
    }

    #[test]
    fn a_walk_goes_on_from_any_place() {
        let mut draw = numbers(5);
        for many in [0, 1, 31, 32, 33, 1_000, 5_000] {
            let mut tree: Tree<u64, u64> =
                (0..many).map(|n| (n, n)).fold(Tree::new(), |all, (at, n)| all.insert(at, n));
            for _ in 0..many / 3 {
                tree = tree.remove(&draw(many));
            }
            let all: Vec<u64> = tree.iter().map(|(_, value)| *value).collect();
            for at in [0, 1, 31, 32, 33, all.len() / 2, all.len().saturating_sub(1), all.len(), all.len() + 7] {
                let rest = tree.iter_from(at);
                assert_eq!(rest.len(), all.len().saturating_sub(at));
                assert_eq!(rest.map(|(_, value)| *value).collect::<Vec<_>>(), all[at.min(all.len())..]);
                let mut walk = tree.cursor();
                walk.skip(at);
                let gone = std::iter::from_fn(|| walk.advance(|_| {}).then(|| *walk.current().expect("a value")));
                assert_eq!(gone.collect::<Vec<_>>(), all[at.min(all.len())..]);
            }
        }
    }

    #[test]
    fn a_tree_is_the_map_its_changes_make_and_its_old_versions_stay_as_they_were() {
        let mut draw = numbers(7);
        let mut tree: Tree<u64, u64> = Tree::new();
        let mut model: BTreeMap<u64, u64> = BTreeMap::new();
        let mut versions: Vec<(Tree<u64, u64>, BTreeMap<u64, u64>)> = Vec::new();
        for step in 0..20_000 {
            let key = draw(3_000);
            if draw(3) == 0 {
                tree = tree.remove(&key);
                model.remove(&key);
            } else {
                tree = tree.insert(key, step);
                model.insert(key, step);
            }
            if step % 997 == 0 {
                versions.push((tree.clone(), model.clone()));
            }
        }
        for (tree, model) in versions.iter().chain([(tree.clone(), model.clone())].iter()) {
            assert_eq!(tree.len(), model.len());
            shape(tree);
            assert!(tree.iter().map(|(k, v)| (*k, *v)).eq(model.iter().map(|(k, v)| (*k, *v))));
            for (at, (key, value)) in model.iter().enumerate().step_by(37) {
                assert_eq!(tree.get(key), Some(value));
                assert_eq!(tree.nth(at), Some((key, value)));
                assert_eq!(tree.rank(key), at);
                // From a key on, and from past it: the entries in their order, as many as are asked for.
                for (from, many) in [(*key, 1), (key + 1, 1), (*key, 70), (key + 1, 0)] {
                    let mut found = Vec::new();
                    tree.each_from(&from, |key, value| {
                        found.push((*key, *value));
                        found.len() < many
                    });
                    let wanted: Vec<(u64, u64)> =
                        model.range(from..).take(many.max(1)).map(|(k, v)| (*k, *v)).collect();
                    assert_eq!(found, wanted, "from {from}, {many}");
                }
            }
            assert_eq!(tree.get(&5_000), None);
        }
    }

    // Entries put in a tree and taken out of it where it is make the map the same changes make, as tall and as full
    // as one changed by making it again, whatever of it others hold, who keep what they held. A tree nobody else
    // holds is changed as it is, and one that is shared is not made again for an entry it has not.
    #[test]
    fn a_tree_changed_where_it_is_is_the_map_its_changes_make_and_leaves_what_others_hold() {
        let mut draw = numbers(17);
        let mut tree: Tree<u64, u64> = Tree::new();
        let mut model: BTreeMap<u64, u64> = BTreeMap::new();
        let mut versions: Vec<(Tree<u64, u64>, BTreeMap<u64, u64>)> = Vec::new();
        for step in 0..40_000 {
            let key = draw(3_000);
            // It fills and empties by turns, so its nodes are split and put together again.
            let emptying = (step / 6_000) % 2 == 1;
            if draw(4) < if emptying { 3 } else { 1 } {
                assert_eq!(tree.take(&key), model.remove(&key).is_some());
            } else {
                tree.put(key, step);
                model.insert(key, step);
            }
            if step % 1_499 == 0 {
                versions.push((tree.clone(), model.clone()));
            }
        }
        for (tree, model) in versions.iter().chain([(tree.clone(), model.clone())].iter()) {
            assert_eq!(tree.len(), model.len());
            shape(tree);
            assert!(tree.iter().map(|(k, v)| (*k, *v)).eq(model.iter().map(|(k, v)| (*k, *v))));
            for (at, (key, value)) in model.iter().enumerate().step_by(29) {
                assert_eq!((tree.get(key), tree.nth(at), tree.rank(key)), (Some(value), Some((key, value)), at));
            }
        }
        for key in model.keys() {
            assert!(tree.take(key));
        }
        assert!(tree.is_empty() && tree.root.is_none() && !tree.take(&7));
        // Where it is: the leaf of a tree nobody else holds is the one it was, and one another tree holds is left to
        // it, unless the entry is not there to take.
        let place = |tree: &Tree<u64, u64>| Arc::as_ptr(tree.root.as_ref().expect("a root"));
        let mut alone: Tree<u64, u64> = Tree::from_sorted((0..20).map(|n| (n, n)));
        let was = place(&alone);
        assert!(alone.take(&7));
        assert_eq!(place(&alone), was);
        let other = alone.clone();
        assert!(!alone.take(&7));
        assert_eq!(place(&alone), was);
        assert!(alone.take(&8));
        assert_ne!(place(&alone), was);
        assert_eq!((alone.len(), other.len(), other.get(&8)), (18, 19, Some(&8)));
    }

    // Entries taken out of a tree together leave the map that taking them one at a time leaves, and a tree of the
    // same rules: few of many, most of them, all of them, and keys the tree has not among them. Another tree that
    // shares its nodes keeps what it held, and a tree nobody else holds is changed as it is.
    #[test]
    fn entries_taken_together_leave_what_taking_each_leaves_and_what_others_hold() {
        let mut draw = numbers(23);
        for (size, one_in) in [(0, 2), (1, 1), (1, 2), (40, 3), (700, 1), (3_000, 2), (3_000, 10), (3_000, 500)] {
            // Every other number is a key of the tree, so half of what is asked for is not there.
            let mut tree: Tree<u64, u64> = Tree::from_sorted((0..size).map(|n| (n * 2, n)));
            let mut model: BTreeMap<u64, u64> = (0..size).map(|n| (n * 2, n)).collect();
            let other = tree.clone();
            let gone: Vec<u64> = (0..size * 2).filter(|_| draw(one_in) == 0).collect();
            let had = gone.iter().filter(|key| model.remove(key).is_some()).count();
            assert_eq!(tree.take_each(&gone), had, "{size} entries, one in {one_in}");
            assert_eq!(tree.len(), model.len());
            shape(&tree);
            assert!(tree.iter().map(|(k, v)| (*k, *v)).eq(model.iter().map(|(k, v)| (*k, *v))));
            for (at, (key, value)) in model.iter().enumerate().step_by(7) {
                assert_eq!((tree.get(key), tree.nth(at), tree.rank(key)), (Some(value), Some((key, value)), at));
            }
            assert_eq!(tree.root.is_none(), model.is_empty());
            // One put together by taking each is as tall, and holds no more nodes than twice as many.
            let mut each = other.clone();
            for key in &gone {
                each.take(key);
            }
            let ((tall, leaves), (as_tall, as_many)) = (shape(&tree), shape(&each));
            assert!(tall <= as_tall && leaves <= as_many * 2, "{size} entries, one in {one_in}");
            // What the other tree held is there still.
            assert_eq!(other.len(), usize::try_from(size).expect("a size"));
            assert!(other.iter().map(|(k, v)| (*k, *v)).eq((0..size).map(|n| (n * 2, n))));
        }
        let place = |tree: &Tree<u64, u64>| Arc::as_ptr(tree.root.as_ref().expect("a root"));
        let mut alone: Tree<u64, u64> = Tree::from_sorted((0..20).map(|n| (n, n)));
        let was = place(&alone);
        assert_eq!(alone.take_each(&[3, 4, 11]), 3);
        assert_eq!(place(&alone), was);
        assert_eq!(alone.take_each(&[]), 0);
        assert_eq!((alone.len(), alone.get(&4), alone.get(&5)), (17, None, Some(&5)));
        // A tree that shares its nodes makes none again for keys it has not, and for one it has those on the way to it.
        let mut tree: Tree<u64, u64> = Tree::from_sorted((0..3_000).map(|n| (n * 2, n)));
        let other = tree.clone();
        assert_eq!(tree.take_each(&[1, 301, 5_999]), 0);
        assert_eq!(nodes(&tree), nodes(&other));
        assert_eq!(tree.take_each(&[1, 300, 5_999]), 1);
        let (now, before) = (nodes(&tree), nodes(&other));
        assert_eq!(now.iter().filter(|node| before.contains(node)).count(), before.len() - shape(&other).0 - 1);
        assert_eq!((tree.len(), other.len(), tree.get(&300), other.get(&300)), (2_999, 3_000, None, Some(&150)));
    }

    // Values changed where they are leave the map the same changes make, under the keys they had, in a tree of the
    // same nodes: those `holds` names are each changed once, with their key, and no other is. A tree nobody else
    // holds is changed as it is. Of one that shares its nodes with another, the nodes a changed value is in are made
    // again, the others stay shared, and the other tree keeps what it held.
    #[test]
    fn values_changed_where_they_are_leave_what_others_hold_and_make_again_only_the_nodes_they_are_in() {
        fn changed(asked: &dyn Fn(u64) -> bool, size: u64) -> impl Iterator<Item = (u64, u64)> + '_ {
            (0..size).map(move |n| (n, if asked(n) { n + 1_000_000 } else { n }))
        }
        let size = 5_000;
        let whole = || Tree::from_sorted((0..size).map(|n| (n, n)));
        let (some, one): (&dyn Fn(u64) -> bool, &dyn Fn(u64) -> bool) = (&|n| n % 7 == 3, &|n| n == 4_321);
        for asked in [some, one, &|_| true, &|_| false] {
            let adds = || Adds { asked, by: 1_000_000, own: 0, made: 0 };
            let count = (0..size).filter(|n| asked(*n)).count();
            // Alone: the nodes are the ones it had.
            let mut alone: Tree<u64, u64> = whole();
            let (were, mut change) = (nodes(&alone), adds());
            assert_eq!(alone.change(None, &mut change), count > 0);
            assert_eq!((change.own, change.made), (count, 0));
            assert!(alone.iter().map(|(k, v)| (*k, *v)).eq(changed(asked, size)));
            assert_eq!(nodes(&alone), were);
            shape(&alone);
            // Shared: the other keeps what it had, and shares every node no changed value is in.
            let mut tree: Tree<u64, u64> = whole();
            let (other, mut change) = (tree.clone(), adds());
            assert_eq!(tree.change(None, &mut change), count > 0);
            assert_eq!((change.own, change.made), (0, count));
            assert!(tree.iter().map(|(k, v)| (*k, *v)).eq(changed(asked, size)));
            assert!(other.iter().map(|(k, v)| (*k, *v)).eq((0..size).map(|n| (n, n))));
            shape(&tree);
            let (now, before) = (nodes(&tree), nodes(&other));
            let kept = now.iter().filter(|node| before.contains(node)).count();
            match count {
                0 => assert_eq!(kept, before.len(), "nothing changed, and nothing made again"),
                1 => assert_eq!(kept, before.len() - shape(&tree).0 - 1, "the nodes on the way to one value"),
                _ => assert_eq!(kept, 0, "a value changed in every leaf"),
            }
            // The nodes made again are its own, and the others are the other's too: each value is changed where it
            // is or made again by which of them its leaf is.
            let (were, mut change) = (nodes(&tree), Adds { asked: &|_| true, by: 0, own: 0, made: 0 });
            assert!(tree.change(None, &mut change));
            assert_eq!(change.own + change.made, usize::try_from(size).expect("a size"));
            match count {
                0 => assert_eq!(change.own, 0),
                1 => assert!(change.own > 0 && change.made > 0, "{} and {}", change.own, change.made),
                _ => assert_eq!(change.made, 0),
            }
            assert!(other.iter().map(|(k, v)| (*k, *v)).eq((0..size).map(|n| (n, n))));
            // Its own again once the other is gone: the next change makes no node.
            drop(other);
            let (were, mut change) = (if count > 1 { were } else { nodes(&tree) }, adds());
            tree.change(None, &mut change);
            assert_eq!((change.own, change.made), (count, 0));
            assert_eq!(nodes(&tree), were);
        }
    }

    #[test]
    fn values_of_keys_changed_together_are_those_keys_values_and_only_the_nodes_on_the_way_are_gone_into() {
        let size = 5_000_u64;
        // Every other number is a key, so half of what is asked for is not there.
        let whole = || Tree::from_sorted((0..size).map(|n| (n * 2, n)));
        let every = || Adds { asked: &|_| true, by: 1_000_000, own: 0, made: 0 };
        let spread = |step: usize| (0..size * 2 + 10).step_by(step).collect::<Vec<u64>>();
        let few = vec![0, 2, 3, 4_000, 4_002, 9_998, 9_999, 20_000];
        for keys in [few, vec![], vec![4_321], vec![4_322], spread(1), spread(2), spread(63), spread(64), spread(130)] {
            let there = |key: u64| key.is_multiple_of(2) && key < size * 2 && keys.binary_search(&key).is_ok();
            let count = keys.iter().filter(|key| there(**key)).count();
            let changed = || (0..size).map(|n| (n * 2, if there(n * 2) { n + 1_000_000 } else { n }));
            // Alone: the values of the keys change where they are, and no other value is given.
            let mut alone: Tree<u64, u64> = whole();
            let (were, mut change) = (nodes(&alone), every());
            assert_eq!(alone.change(Some(&keys), &mut change), count > 0, "{keys:?}");
            assert_eq!((change.own, change.made), (count, 0), "{keys:?}");
            assert!(alone.iter().map(|(k, v)| (*k, *v)).eq(changed()), "{keys:?}");
            assert_eq!(nodes(&alone), were);
            shape(&alone);
            // Shared: the other keeps what it had, and only the nodes on the way to a key that is there are made
            // again.
            let mut tree: Tree<u64, u64> = whole();
            let (other, mut change) = (tree.clone(), every());
            assert_eq!(tree.change(Some(&keys), &mut change), count > 0, "{keys:?}");
            assert_eq!((change.own, change.made), (0, count), "{keys:?}");
            assert!(tree.iter().map(|(k, v)| (*k, *v)).eq(changed()), "{keys:?}");
            assert!(other.iter().map(|(k, v)| (*k, *v)).eq((0..size).map(|n| (n * 2, n))));
            let (now, before, depth) = (nodes(&tree), nodes(&other), shape(&tree).0);
            let kept = now.iter().filter(|node| before.contains(node)).count();
            match count {
                0 => assert_eq!(kept, before.len(), "nothing changed, and nothing made again"),
                1 => assert_eq!(kept, before.len() - depth - 1, "the nodes on the way to one value"),
                _ => assert!(kept < before.len() - depth - 1, "{keys:?}"),
            }
            // The same keys again: the nodes made are its own, so their values change where they are, and a key
            // beside them in a node the other still holds is made again.
            let mut change = every();
            tree.change(Some(&keys), &mut change);
            assert_eq!((change.own, change.made), (count, 0), "{keys:?}");
            if count == 1 {
                let (beside, mut change) = ([0, 4_322], every());
                assert!(tree.change(Some(&beside), &mut change));
                assert_eq!((change.own, change.made), (1, 1));
            }
            assert!(other.iter().map(|(k, v)| (*k, *v)).eq((0..size).map(|n| (n * 2, n))));
        }
        let mut none: Tree<u64, u64> = Tree::default();
        assert!(!none.change(Some(&[1, 2]), &mut every()));
    }

    // A tree cut in parts that are joined again, some of them left out and others put between, is the map of what was
    // kept, found in by key and by place as any tree is; the parts are shared, and it grows no taller than its
    // entries ask however often it is cut and joined.
    #[test]
    fn trees_joined_are_the_entries_of_one_and_then_of_the_other() {
        let mut draw = numbers(11);
        let mut below = |n: usize| usize::try_from(draw(n as u64)).expect("a number");
        for size in [0_u64, 1, 5, 33, 200, 5_000] {
            let mut tree: Tree<u64, u64> = Tree::from_sorted((0..size).map(|n| (n * 1_000, n)));
            let mut model: Vec<(u64, u64)> = tree.iter().map(|(key, value)| (*key, *value)).collect();
            for step in 0..400_u64 {
                let from = below(model.len() + 1);
                let to = from + below(model.len() - from + 1).min(3);
                let (left, right) = (tree.slice(0, from), tree.slice(to, model.len()));
                // What is put between: nothing, the part that was there, or entries whose keys fall between the two.
                let (low, high) =
                    (from.checked_sub(1).map_or(0, |at| model[at].0 + 1), model.get(to).map(|next| next.0));
                let fresh: Vec<(u64, u64)> =
                    (low..high.unwrap_or(low + 3).min(low + 3)).map(|key| (key, step)).collect();
                let between = match below(3) {
                    0 => Vec::new(),
                    1 => model[from..to].to_vec(),
                    _ => fresh,
                };
                tree = left.join(&Tree::from_sorted(between.iter().copied())).join(&right);
                model.splice(from..to, between);
                assert_eq!(tree.len(), model.len(), "size {size}, step {step}");
                assert!(tree.iter().map(|(key, value)| (*key, *value)).eq(model.iter().copied()), "{size}, {step}");
                shape(&tree);
                for (at, (key, value)) in model.iter().enumerate().step_by(41) {
                    assert_eq!((tree.get(key), tree.nth(at), tree.rank(key)), (Some(value), Some((key, value)), at));
                }
            }
            let (tall, _) = shape(&tree);
            assert!(tall <= 3, "a tree of {} entries is {tall} tall", tree.len());
        }
        // Joined to an empty tree, a tree is itself.
        let tree: Tree<u64, u64> = Tree::from_sorted((0..100).map(|n| (n, n)));
        assert!(tree.join(&Tree::new()).same(&tree) && Tree::new().join(&tree).same(&tree));
    }

    // Entries put one after another at a place that goes on, each between two parts of the tree, and then taken out
    // one by one, leave a tree as tall as one made whole of as many, with about as many leaves.
    #[test]
    fn a_tree_cut_and_joined_many_times_stays_as_shallow_as_one_made_whole() {
        let mut tree: Tree<u64, u64> = Tree::from_sorted((0..100_000).map(|n| (n << 20, n)));
        let whole = shape(&tree);
        for turn in 0..20_000_usize {
            let at = 50_000 + turn;
            let key = (49_999 << 20) + u64::try_from(turn).expect("a number") + 1;
            let one = Tree::from_sorted([(key, 0)]);
            tree = tree.slice(0, at).join(&one).join(&tree.slice(at, tree.len()));
        }
        let (tall, leaves) = shape(&tree);
        assert_eq!(tree.len(), 120_000);
        assert!(tall <= whole.0 && leaves <= whole.1 * 3 / 2, "{tall} tall with {leaves} leaves, of {whole:?}");
        assert!(tree.iter().map(|(key, _)| *key).is_sorted());
        for turn in 0..110_000_usize {
            let at = (turn * 7_919) % tree.len();
            tree = tree.slice(0, at).join(&tree.slice(at + 1, tree.len()));
        }
        let (tall, leaves) = shape(&tree);
        assert_eq!(tree.len(), 10_000);
        assert!(tall <= whole.0 && leaves <= whole.1, "{tall} tall with {leaves} leaves, of {whole:?}");
        assert!(tree.iter().map(|(key, _)| *key).is_sorted());
    }

    // Entries put after the last and taken away again, over and over, as a stack is filled and emptied, leave the
    // tree as tall as it was: a branch that is left one child keeps it under it, so what is put next is as far down
    // as the rest. And a tree most of whose entries were taken out, here and there, is held in few nodes again.
    #[test]
    fn a_tree_filled_and_emptied_at_its_end_stays_as_tall_and_one_emptied_is_held_in_few_nodes() {
        // More put than taken away each time, about as many, and one more: with a branch of one child made that
        // child wherever it was, the first of these left a quarter of a million entries 31 branches deep.
        for (put, taken) in [(1_100_u64, 500_u64), (1_100, 1_080), (2_100, 2_090), (40, 39)] {
            let mut tree: Tree<u64, u64> = Tree::from_sorted((0..8_192).map(|n| (n, n)));
            let mut next = 8_192;
            for _ in 0..400 {
                tree = (next..next + put).fold(tree, |tree, n| tree.insert(n, n));
                tree = (next + put - taken..next + put).rev().fold(tree, |tree, n| tree.remove(&n));
                next += put - taken;
            }
            let whole: Tree<u64, u64> = Tree::from_sorted((0..next).map(|n| (n, n)));
            let ((tall, leaves), (least, fewest)) = (shape(&tree), shape(&whole));
            assert!(
                tall == least && leaves <= fewest + 1,
                "{tall} tall with {leaves} leaves, not {least} and {fewest}"
            );
            assert!(tree.iter().map(|(key, value)| (*key, *value)).eq((0..next).map(|n| (n, n))));
        }
        let mut tree: Tree<u64, u64> = Tree::from_sorted((0..40_000).map(|n| (n, n)));
        // Nineteen of each twenty taken out: what is left is in leaves that hold eight at least on average.
        let mut draw = numbers(13);
        for key in 0..40_000 {
            if draw(20) != 0 {
                tree = tree.remove(&key);
            }
        }
        let (tall, leaves) = shape(&tree);
        assert!(tall <= 2 && leaves * 8 <= tree.len(), "{} entries in {leaves} leaves, {tall} tall", tree.len());
        assert!(tree.iter().all(|(key, value)| key == value) && tree.iter().map(|(key, _)| *key).is_sorted());
    }

    #[test]
    fn the_changes_between_two_versions_are_the_entries_that_differ() {
        let mut next = numbers(3);
        for size in [0u64, 1, 31, 33, 1000, 5000] {
            let mut tree: Tree<u64, u64> = Tree::from_sorted((0..size).map(|n| (n * 2, n)));
            for round in 0..40 {
                let earlier = tree.clone();
                let before: BTreeMap<u64, u64> = earlier.iter().map(|(k, v)| (*k, *v)).collect();
                for _ in 0..next(20) + u64::from(round == 0) {
                    let key = next(size * 2 + 10);
                    tree = if next(3) == 0 { tree.remove(&key) } else { tree.insert(key, next(1 << 30)) };
                }
                let after: BTreeMap<u64, u64> = tree.iter().map(|(k, v)| (*k, *v)).collect();
                let keys: std::collections::BTreeSet<u64> = before.keys().chain(after.keys()).copied().collect();
                let want: Vec<(u64, Option<u64>, Option<u64>)> = keys
                    .into_iter()
                    .map(|key| (key, before.get(&key).copied(), after.get(&key).copied()))
                    .filter(|(_, was, now)| was != now)
                    .collect();
                assert_eq!(tree.changes_from(&earlier, usize::MAX, |a, b| a == b), Some(want.clone()));
                if want.len() > 1 {
                    assert_eq!(tree.changes_from(&earlier, want.len() - 1, |a, b| a == b), None);
                }
            }
        }
    }

    #[test]
    fn a_leaf_written_in_is_read_beside_the_one_it_was_made_from() {
        let tree: Tree<u64, u64> = Tree::from_sorted((0..100u64).map(|n| (n * 2, n)));
        // A value written in: the one entry, with no entry of another leaf read.
        let asked = std::cell::Cell::new(0);
        let same = |a: &u64, b: &u64| {
            asked.set(asked.get() + 1);
            a == b
        };
        assert_eq!(tree.insert(40, 7).changes_from(&tree, usize::MAX, same), Some(vec![(40, Some(20), Some(7))]));
        assert!(asked.get() <= B, "{} entries read", asked.get());
        // As many keys in a leaf, and not the same ones: the one that went and the one that came.
        let other = tree.remove(&40).insert(41, 9);
        let want = vec![(40, Some(20), None), (41, None, Some(9))];
        assert_eq!(other.changes_from(&tree, usize::MAX, |a, b| a == b), Some(want));
        // The walk stops where it is told to, in a leaf read beside another as anywhere.
        let two = tree.insert(40, 7).insert(42, 8);
        let mut found = Vec::new();
        let stopped = two.differs_from(
            &tree,
            |a, b| a == b,
            |key, _, _| {
                found.push(*key);
                false
            },
        );
        assert!(!stopped && found == [40], "{found:?}");
    }

    #[test]
    fn a_tree_made_in_one_pass_is_the_one_its_entries_make() {
        let tree = Tree::from_sorted((0..10_000u64).map(|n| (n * 2, n)));
        assert_eq!(tree.len(), 10_000);
        assert_eq!(tree.get(&4_000), Some(&2_000));
        assert_eq!(tree.nth(9_999), Some((&19_998, &9_999)));
        assert_eq!(tree.last(), Some((&19_998, &9_999)));
        assert_eq!(tree.iter().len(), 10_000);
        let grown = tree.insert(20_000, 1);
        assert_eq!((grown.len(), tree.len()), (10_001, 10_000));
    }
}
