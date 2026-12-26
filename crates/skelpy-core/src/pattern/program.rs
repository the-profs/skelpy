//! The steps of a pattern, and the characters it does not tell apart.

// A pattern is of so many parts that a step, a row, and a mark of it are each a number of 32 bits.
#![allow(clippy::cast_possible_truncation)]

use super::letters::Set;
use super::read::{Part, Place};
use crate::map::Map;

/// A step of a pattern. Each is by its number, and says which comes after it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Step {
    /// A character of a set: which one of these steps it is.
    Take { nth: u32, then: u32 },
    /// Two ways to go on, the first before the second.
    Either { first: u32, second: u32 },
    /// Only in a place.
    At { place: Place, then: u32 },
    /// Where a group starts, an even mark, or ends, an odd one.
    Mark { mark: u32, then: u32 },
    /// It is found.
    Done,
}

/// What stands beside a place, as far as places tell: nothing, the end of a line, a character of a word, or any other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Beside {
    Nothing,
    Line,
    Word,
    Other,
}

impl Place {
    /// Whether a place is one, by what is before it and after.
    pub fn is(self, before: Beside, after: Beside) -> bool {
        match self {
            Place::Start => before == Beside::Nothing,
            Place::End => after == Beside::Nothing,
            Place::LineStart => matches!(before, Beside::Nothing | Beside::Line),
            Place::LineEnd => matches!(after, Beside::Nothing | Beside::Line),
            Place::Edge => (before == Beside::Word) != (after == Beside::Word),
            Place::NoEdge => (before == Beside::Word) == (after == Beside::Word),
        }
    }
}

/// A pattern as it is looked for: its steps, and the characters in classes, those of one never told apart by it.
#[derive(Debug)]
pub(super) struct Program {
    pub steps: Vec<Step>,
    pub start: u32,
    pub done: u32,
    /// Whether a match is of the whole text, or anywhere in it.
    pub whole: bool,
    /// How many steps take a character, and each of them.
    pub takes: Vec<u32>,
    /// For each class, which of them take its characters, and the step after each.
    pub taking: Vec<Vec<(u32, u32)>>,
    /// For each class, what its characters are beside a place.
    pub beside: Vec<Beside>,
    /// Whether it says anything of a place.
    pub places: bool,
    // How many characters of a text say whether it is found, when the rest of them never do.
    looks: Option<usize>,
    // The steps right before each that take no character, those of a step after those of the one before it, and where
    // each has its own.
    before: Vec<u32>,
    before_at: Vec<u32>,
    // The class of each character of ASCII, and of the others by the first of each range of one class.
    ascii: [u16; 128],
    others: Vec<(u32, u16)>,
}

impl Program {
    pub fn of(part: &Part, whole: bool) -> Program {
        let mut maker = Maker { steps: vec![Step::Done], sets: Vec::new(), known: Map::default(), takes: Vec::new() };
        let start = maker.put(part, 0);
        let Maker { steps, sets, takes, .. } = maker;
        // Each step that takes no character, after the one it goes on to.
        let mut goes: Vec<(u32, u32)> = Vec::new();
        for (at, step) in (0..).zip(&steps) {
            match *step {
                Step::Either { first, second } => goes.extend([(first, at), (second, at)]),
                Step::At { then, .. } | Step::Mark { then, .. } => goes.push((then, at)),
                Step::Take { .. } | Step::Done => {}
            }
        }
        goes.sort_unstable();
        let before_at =
            (0..=steps.len() as u32).map(|step| goes.partition_point(|(to, _)| *to < step) as u32).collect();
        let classes = Classes::of(&sets, &steps);
        let mut taking = vec![Vec::new(); classes.sets.len()];
        for (class, held) in classes.sets.iter().enumerate() {
            let taken = (0..).zip(&takes).filter(|(_, (_, set))| held[*set]);
            taking[class] = taken
                .filter_map(|(nth, (step, _))| match steps[*step as usize] {
                    Step::Take { then, .. } => Some((nth, then)),
                    _ => None,
                })
                .collect();
        }
        Program {
            places: steps.iter().any(|step| matches!(step, Step::At { .. })),
            // One more than it takes, which says what is after it, and that it is not all of the text.
            looks: part.takes_most().filter(|_| whole || part.is_at_start()).map(|most| most + 1),
            steps,
            start,
            done: 0,
            whole,
            takes: takes.into_iter().map(|(step, _)| step).collect(),
            taking,
            beside: classes.beside,
            before: goes.into_iter().map(|(_, from)| from).collect(),
            before_at,
            ascii: classes.ascii,
            others: classes.others,
        }
    }

    /// What of a text says whether the pattern is found: its first characters, when it is found only there and takes so
    /// many at most, and all of it otherwise.
    pub fn looked_at<'t>(&self, text: &'t str) -> &'t str {
        match self.looks {
            Some(many) if many < text.len() => text.char_indices().nth(many).map_or(text, |(end, _)| &text[..end]),
            _ => text,
        }
    }

    /// How many classes there are.
    pub fn classes(&self) -> usize {
        self.taking.len()
    }

    /// The steps right before one that take no character.
    pub fn right_before(&self, step: u32) -> &[u32] {
        let at = step as usize;
        &self.before[self.before_at[at] as usize..self.before_at[at + 1] as usize]
    }

    /// The class of a character of ASCII.
    pub fn of_ascii(&self, byte: u8) -> usize {
        self.ascii[usize::from(byte & 0x7f)].into()
    }

    /// The class of any other.
    pub fn of_other(&self, c: char) -> usize {
        let after = self.others.partition_point(|(first, _)| *first <= c.into());
        self.others[after.saturating_sub(1)].1.into()
    }
}

// The classes of the characters: which sets hold those of each.
struct Classes {
    sets: Vec<Vec<bool>>,
    beside: Vec<Beside>,
    ascii: [u16; 128],
    others: Vec<(u32, u16)>,
}

impl Classes {
    // Characters are of one class when the same sets hold them, and they are the same beside a place.
    fn of(sets: &[Set], steps: &[Step]) -> Classes {
        let places = |wanted: &[Place]| {
            steps.iter().any(|step| matches!(step, Step::At { place, .. } if wanted.contains(place)))
        };
        let lines = places(&[Place::LineStart, Place::LineEnd]).then(|| Set::one('\n'));
        let words = places(&[Place::Edge, Place::NoEdge]).then(Set::word);
        let all: Vec<&Set> = sets.iter().chain(&lines).chain(&words).collect();
        // The first character of each range any set starts or ends at.
        let mut firsts: Vec<u32> = vec![0, 128];
        for (first, last) in all.iter().flat_map(|set| set.ranges()) {
            firsts.extend([*first, *last + 1]);
        }
        firsts.sort_unstable();
        firsts.dedup();
        firsts.retain(|first| *first <= char::MAX.into());
        let mut known: Map<Vec<bool>, u16> = Map::default();
        let mut classes = Classes { sets: Vec::new(), beside: Vec::new(), ascii: [0; 128], others: Vec::new() };
        // Of each set, the range that is not all before the character looked at, and whether that is in it.
        let mut nth = vec![0; all.len()];
        let mut held = vec![false; all.len()];
        for (n, first) in firsts.iter().enumerate() {
            for ((set, nth), held) in all.iter().zip(&mut nth).zip(&mut held) {
                let ranges = set.ranges();
                while ranges.get(*nth).is_some_and(|(_, last)| last < first) {
                    *nth += 1;
                }
                *held = ranges.get(*nth).is_some_and(|(from, _)| from <= first);
            }
            let class = known.get(&held).copied().unwrap_or_else(|| {
                let class = u16::try_from(classes.sets.len()).unwrap_or(u16::MAX);
                let mut places = held[sets.len()..].iter();
                let is_line = lines.is_some() && places.next() == Some(&true);
                let is_word = words.is_some() && places.next() == Some(&true);
                classes.beside.push(match (is_line, is_word) {
                    (true, _) => Beside::Line,
                    (_, true) => Beside::Word,
                    _ => Beside::Other,
                });
                classes.sets.push(held[..sets.len()].to_vec());
                known.insert(held.clone(), class);
                class
            });
            let end = firsts.get(n + 1).copied().unwrap_or(u32::MAX);
            if *first < 128 {
                classes.ascii[*first as usize..end.min(128) as usize].fill(class);
            } else if classes.others.last().is_none_or(|(_, before)| *before != class) {
                classes.others.push((*first, class));
            }
        }
        classes
    }
}

// The steps as they are made, from the last to the first.
struct Maker {
    steps: Vec<Step>,
    sets: Vec<Set>,
    known: Map<Set, usize>,
    // The steps that take a character, each with its set.
    takes: Vec<(u32, usize)>,
}

impl Maker {
    fn add(&mut self, step: Step) -> u32 {
        self.steps.push(step);
        self.steps.len() as u32 - 1
    }

    // The two ways, the one that is gone first.
    fn either(&mut self, way: u32, past: u32, greedy: bool) -> u32 {
        let (first, second) = if greedy { (way, past) } else { (past, way) };
        self.add(Step::Either { first, second })
    }

    // The first step of a part, after which another comes.
    fn put(&mut self, part: &Part, then: u32) -> u32 {
        match part {
            Part::One(set) => {
                let set = *self.known.entry(set.clone()).or_insert_with(|| {
                    self.sets.push(set.clone());
                    self.sets.len() - 1
                });
                let step = self.add(Step::Take { nth: self.takes.len() as u32, then });
                self.takes.push((step, set));
                step
            }
            Part::At(place) => self.add(Step::At { place: *place, then }),
            Part::All(parts) => parts.iter().rev().fold(then, |then, part| self.put(part, then)),
            Part::Either(parts) => {
                let ways: Vec<u32> = parts.iter().map(|part| self.put(part, then)).collect();
                let last = ways.len() - 1;
                ways[..last].iter().rev().fold(ways[last], |past, way| self.either(*way, past, true))
            }
            Part::Many { part, least, most, greedy } => {
                let (mut then, always) = match most {
                    Some(most) => {
                        let after = then;
                        let mut then = then;
                        for _ in *least..*most {
                            let way = self.put(part, then);
                            then = self.either(way, after, *greedy);
                        }
                        (then, *least)
                    }
                    None => self.on_and_on(part, *least, then, *greedy),
                };
                for _ in 0..always {
                    then = self.put(part, then);
                }
                then
            }
            Part::Group(n, part) => {
                let mark = 2 * *n as u32;
                let end = self.add(Step::Mark { mark: mark + 1, then });
                let start = self.put(part, end);
                self.add(Step::Mark { mark, then: start })
            }
        }
    }

    // A part repeated on and on, and how many times it is still to be put before that.
    fn on_and_on(&mut self, part: &Part, least: u32, then: u32, greedy: bool) -> (u32, u32) {
        let again = self.either(0, 0, greedy);
        let way = self.put(part, again);
        let (first, second) = if greedy { (way, then) } else { (then, way) };
        self.steps[again as usize] = Step::Either { first, second };
        if least > 0 {
            (way, least - 1)
        } else if part.may_be_empty() {
            // Gone round once at least, and then not at all: as going round with no character ends it, what it would do
            // after is not lost.
            (self.either(way, then, greedy), 0)
        } else {
            (again, 0)
        }
    }
}
