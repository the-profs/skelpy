//! Sets of characters, and those a pattern names: `\d`, `\w`, `\s`, `\p{Lu}`.

use crate::text::is_space;
use std::sync::OnceLock;

/// What each character is, as Unicode says it: from the first on, so many of a kind (`scripts/letters.ts`).
const LETTERS: &str = include_str!("../../data/letters.txt");

/// The last character there is.
const LAST: u32 = char::MAX as u32;

/// The kinds of the characters of a text, by the letters of the file.
const WORD: &str = "ulomdrc";

/// What `\p{…}` names, and the kinds of the file it is.
pub(super) const NAMED: [(&str, &str); 8] =
    [("L", "ulo"), ("Lu", "u"), ("Ll", "l"), ("M", "m"), ("N", "drn"), ("Nd", "d"), ("P", "cp"), ("S", "s")];

/// A set of characters: ranges, each from its first to its last, in order and apart.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Set(Vec<(u32, u32)>);

impl Set {
    /// The characters of some ranges, in any order.
    pub fn of(mut ranges: Vec<(u32, u32)>) -> Set {
        ranges.sort_unstable();
        let mut apart: Vec<(u32, u32)> = Vec::with_capacity(ranges.len());
        for (first, last) in ranges {
            match apart.last_mut() {
                Some(before) if first <= before.1.saturating_add(1) => before.1 = before.1.max(last),
                _ => apart.push((first, last)),
            }
        }
        Set(apart)
    }

    /// One character.
    pub fn one(c: char) -> Set {
        Set(vec![(c.into(), c.into())])
    }

    /// Every character.
    pub fn every() -> Set {
        Set(vec![(0, LAST)])
    }

    /// The digits `Int.parse` reads.
    pub fn digits() -> Set {
        Set(vec![('0'.into(), '9'.into())])
    }

    /// The spaces `trim` takes away.
    pub fn spaces() -> Set {
        static SPACES: OnceLock<Set> = OnceLock::new();
        let of = |c: u32| char::from_u32(c).is_some_and(is_space).then_some((c, c));
        SPACES.get_or_init(|| Set::of((0..=0xffff).filter_map(of).collect())).clone()
    }

    /// What a word is made of, in any language: letters and their marks, digits, `_` and the like, the letters in a
    /// circle, and the two signs that join letters or keep them apart.
    pub fn word() -> Set {
        const MORE: [(u32, u32); 5] =
            [(0x200c, 0x200d), (0x24b6, 0x24e9), (0x1f130, 0x1f149), (0x1f150, 0x1f169), (0x1f170, 0x1f189)];
        static WORDS: OnceLock<Set> = OnceLock::new();
        WORDS.get_or_init(|| Set::of([&Set::kinds(WORD).0[..], &MORE].concat())).clone()
    }

    /// The characters of these kinds, by their letters in the file.
    pub fn kinds(wanted: &str) -> Set {
        Set::of(kinds().iter().filter(|(_, _, kind)| wanted.contains(*kind)).map(|(a, b, _)| (*a, *b)).collect())
    }

    /// The ranges, each from its first character to its last.
    pub fn ranges(&self) -> &[(u32, u32)] {
        &self.0
    }

    pub fn has(&self, c: u32) -> bool {
        let after = self.0.partition_point(|(first, _)| *first <= c);
        after > 0 && c <= self.0[after - 1].1
    }

    /// Every other character.
    pub fn others(&self) -> Set {
        let mut others = Vec::with_capacity(self.0.len() + 1);
        let mut from = 0;
        for (first, last) in &self.0 {
            if from < *first {
                others.push((from, first - 1));
            }
            from = last + 1;
        }
        if from <= LAST {
            others.push((from, LAST));
        }
        Set(others)
    }

    /// The same characters, capital and small.
    pub fn any_case(self) -> Set {
        let mut set = self;
        loop {
            let more: Vec<(u32, u32)> =
                cases().iter().filter(|(a, b)| set.has(*a) && !set.has(*b)).map(|(_, b)| (*b, *b)).collect();
            if more.is_empty() {
                return set;
            }
            set = Set::of([set.0, more].concat());
        }
    }
}

// The ranges of the file, each with the letter of its kind.
fn kinds() -> &'static [(u32, u32, char)] {
    static KINDS: OnceLock<Vec<(u32, u32, char)>> = OnceLock::new();
    KINDS.get_or_init(|| {
        let mut ranges = Vec::new();
        let mut from = 0;
        for run in LETTERS.trim_end().split_inclusive(|c: char| c.is_ascii_lowercase()).collect::<Vec<_>>().windows(2) {
            // A letter ends what comes before it, and the count it is of follows.
            let kind = run[0].chars().next_back().unwrap_or_default();
            let count = run[1].trim_end_matches(|c: char| c.is_ascii_lowercase());
            let n = u32::from_str_radix(count, 36).unwrap_or_default();
            if kind == 'z' {
                ranges.extend((0..2 * n).map(|i| (from + i, from + i, if i % 2 == 0 { 'u' } else { 'l' })));
                from += 2 * n;
            } else {
                ranges.push((from, from + n - 1, kind));
                from += n;
            }
        }
        ranges
    })
}

// Each character that has another case, with that one, both ways.
fn cases() -> &'static [(u32, u32)] {
    static CASES: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    // The last of them, past which no script has two cases.
    const PAST: u32 = 0x1f000;
    // The `i` of Turkish without a dot, and its capital with one, are not the `I` and the `i` of any other language.
    const APART: [char; 2] = ['ı', 'İ'];
    CASES.get_or_init(|| {
        let mut pairs = Vec::new();
        for c in (0..PAST).filter_map(char::from_u32).filter(|c| !APART.contains(c)) {
            let (mut small, mut capital) = (c.to_lowercase(), c.to_uppercase());
            for other in [(small.next(), small.next()), (capital.next(), capital.next())] {
                if let (Some(other), None) = other
                    && other != c
                {
                    pairs.extend([(c.into(), other.into()), (other.into(), c.into())]);
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        pairs
    })
}
