//! Who reads what (docs/design/views.md, "What a paint draws"): each thing the parts of a screen read of what the
//! window holds and changes, kept once, with what it held when it was last looked at and the parts that read it. A part
//! is an element or a row of a `for`, by a number its window gives it. A paint looks at each thing once and draws again
//! the parts that read one that is no more what it was; so a paint costs the things read and the parts that change, and
//! not the parts there are.

use crate::holes::Read;
use crate::session::Session;
use skelpy_core::map::{Map, Set};
use skelpy_core::value::Value;
use std::hash::{BuildHasher, Hasher};
use std::sync::Arc;

// The parts that read a thing. Most things are read by one part; a name every row of a long list reads is read by
// many, each found and taken away at the cost of one.
enum Parts {
    One(u32),
    Many(Set<u32>),
}

struct Thing {
    read: Read,
    hash: u64,
    parts: Parts,
}

/// Each thing read, and the parts that read it.
#[derive(Default)]
pub struct Watch {
    // The things, each at a place it keeps while a part reads it; a place left is taken by the next thing.
    things: Vec<Option<Thing>>,
    free: Vec<u32>,
    // Where the things of each hash are.
    by: Map<u64, Vec<u32>>,
}

impl Watch {
    // The place of a thing a part read, which is from now on one of the parts that read it.
    fn keep(&mut self, read: Read, part: u32) -> u32 {
        let mut state = self.by.hasher().build_hasher();
        read.hash_of_one(&mut state);
        let hash = state.finish();
        let places = self.by.entry(hash).or_default();
        for at in places.iter() {
            if let Some(Some(thing)) = self.things.get_mut(*at as usize)
                && thing.read.of_one(&read)
            {
                match &mut thing.parts {
                    Parts::One(other) => thing.parts = Parts::Many([*other, part].into_iter().collect()),
                    Parts::Many(parts) => {
                        parts.insert(part);
                    }
                }
                return *at;
            }
        }
        let thing = Some(Thing { read, hash, parts: Parts::One(part) });
        let at = if let Some(at) = self.free.pop() {
            self.things[at as usize] = thing;
            at
        } else {
            self.things.push(thing);
            u32::try_from(self.things.len() - 1).unwrap_or(u32::MAX)
        };
        places.push(at);
        at
    }

    /// A part was drawn, and read these: from now on it is one of the parts that read each, in place of the things it
    /// read before, `held`. A part that read the same things again, as most do, is left as it is.
    pub fn read(&mut self, part: u32, read: &mut Vec<Read>, held: &mut Vec<u32>) {
        let is = |(at, read): (&u32, &Read)| {
            self.things.get(*at as usize).and_then(Option::as_ref).is_some_and(|thing| thing.read.of_one(read))
        };
        if held.len() == read.len() && held.iter().zip(read.iter()).all(is) {
            read.clear();
            return;
        }
        self.gone(part, held);
        for read in read.drain(..) {
            held.push(self.keep(read, part));
        }
    }

    /// A part is no more, or reads other things: it is none of the parts that read those it read, and a thing no part
    /// reads is kept no longer.
    pub fn gone(&mut self, part: u32, held: &mut Vec<u32>) {
        for at in held.drain(..) {
            let Some(place) = self.things.get_mut(at as usize) else { continue };
            let Some(thing) = place else { continue };
            let left = match &mut thing.parts {
                Parts::One(only) => usize::from(*only != part),
                Parts::Many(parts) => {
                    parts.remove(&part);
                    parts.len()
                }
            };
            if left > 0 {
                continue;
            }
            let hash = thing.hash;
            *place = None;
            self.free.push(at);
            if let Some(places) = self.by.get_mut(&hash) {
                places.retain(|other| *other != at);
                if places.is_empty() {
                    self.by.remove(&hash);
                }
            }
        }
    }

    /// The things looked at again: the parts that read one that is no more what it was are put after `parts`, and each
    /// such thing is from now on what it is now.
    pub fn changed(&mut self, session: &Session, owns: &Map<Arc<str>, Value>, parts: &mut Vec<u32>) {
        for thing in self.things.iter_mut().flatten() {
            if thing.read.changed(session, owns) {
                match &thing.parts {
                    Parts::One(part) => parts.push(*part),
                    Parts::Many(many) => parts.extend(many.iter().copied()),
                }
            }
        }
    }

    /// What a part read, each thing as it was last looked at, in the order the part read them.
    pub fn of<'w>(&'w self, held: &'w [u32]) -> impl Iterator<Item = &'w Read> {
        held.iter().filter_map(|at| self.things.get(*at as usize)?.as_ref()).map(|thing| &thing.read)
    }

    /// How many things are kept.
    #[must_use]
    pub fn len(&self) -> usize {
        self.things.len() - self.free.len()
    }

    /// Whether nothing is kept.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(name: &str) -> Read {
        Read::Own(name.into(), None)
    }

    // The parts told that what they read changed, with the own values as they are now.
    fn changed(watch: &mut Watch, owns: &Map<Arc<str>, Value>) -> Vec<u32> {
        let mut parts = Vec::new();
        watch.changed(&Session::new(&[], "s"), owns, &mut parts);
        parts.sort_unstable();
        parts
    }

    #[test]
    fn a_thing_is_kept_once_for_the_parts_that_read_it_and_while_one_does() {
        let mut watch = Watch::default();
        let (mut one, mut two, mut three) = (Vec::new(), Vec::new(), Vec::new());
        watch.read(1, &mut vec![own("a"), own("b")], &mut one);
        watch.read(2, &mut vec![own("a")], &mut two);
        watch.read(3, &mut vec![own("a")], &mut three);
        assert_eq!(watch.len(), 2);
        let mut owns = Map::default();
        owns.insert("a".into(), Value::Int(1));
        assert_eq!(changed(&mut watch, &owns), [1, 2, 3]);
        assert_eq!(changed(&mut watch, &owns), [], "each thing is from then on what it was found to be");
        // A part that is no more is told of nothing, and the others still are.
        watch.gone(2, &mut two);
        assert!(two.is_empty());
        owns.insert("a".into(), Value::Int(2));
        assert_eq!(changed(&mut watch, &owns), [1, 3]);
        // A part that does not read a thing takes none of its readers away.
        watch.gone(3, &mut one.clone());
        watch.gone(3, &mut three);
        owns.insert("a".into(), Value::Int(3));
        owns.insert("b".into(), Value::Int(3));
        assert_eq!(changed(&mut watch, &owns), [1, 1], "the part left, once for each of the two things it reads");
        assert_eq!(watch.len(), 2);
        // Once no part reads a thing, nothing is kept of it.
        watch.gone(1, &mut one);
        assert!(watch.is_empty() && watch.by.is_empty(), "{} {:?}", watch.len(), watch.by);
        assert_eq!(watch.free.len(), watch.things.len());
    }

    #[test]
    fn a_part_reads_what_it_read_when_it_was_last_drawn() {
        let mut watch = Watch::default();
        let mut held = Vec::new();
        watch.read(1, &mut vec![own("a"), own("b")], &mut held);
        // As many things, and another among them.
        watch.read(1, &mut vec![own("a"), own("c")], &mut held);
        assert_eq!(watch.len(), 2);
        let mut owns = Map::default();
        owns.insert("b".into(), Value::Int(1));
        assert_eq!(changed(&mut watch, &owns), []);
        owns.insert("c".into(), Value::Int(1));
        assert_eq!(changed(&mut watch, &owns), [1]);
        // The same things again leave it where it is, and each thing what it was last found to be.
        let places = held.clone();
        let mut read = vec![own("a"), own("c")];
        watch.read(1, &mut read, &mut held);
        assert!(read.is_empty());
        assert_eq!(held, places);
        assert_eq!(changed(&mut watch, &owns), []);
        let names: Vec<String> = watch.of(&held).map(|read| format!("{read:?}")).collect();
        assert_eq!(names, ["Own(\"a\", None)", "Own(\"c\", Some(Int(1)))"]);
    }

    #[test]
    fn a_place_left_is_taken_by_the_next_thing() {
        let mut watch = Watch::default();
        let (mut one, mut two) = (Vec::new(), Vec::new());
        watch.read(1, &mut vec![own("a")], &mut one);
        watch.gone(1, &mut one);
        watch.read(2, &mut vec![own("b")], &mut two);
        assert_eq!((watch.len(), watch.things.len()), (1, 1));
        let mut owns = Map::default();
        owns.insert("a".into(), Value::Int(1));
        assert_eq!(changed(&mut watch, &owns), []);
        owns.insert("b".into(), Value::Int(1));
        assert_eq!(changed(&mut watch, &owns), [2]);
    }
}
