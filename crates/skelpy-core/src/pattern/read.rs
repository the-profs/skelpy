//! What a pattern says, read from its text.

use super::letters::{NAMED, Set};
use super::{GROUPS_DEEP, Mistake, PARTS_MOST, TIMES_MOST};

/// A place between two characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// `^`: the start of the text.
    Start,
    /// `$`: its end.
    End,
    /// `^` with `(?m)`: the start of a line.
    LineStart,
    /// `$` with `(?m)`: the end of a line.
    LineEnd,
    /// `\b`: where a word starts or ends.
    Edge,
    /// `\B`: anywhere else.
    NoEdge,
}

/// A part of a pattern.
#[derive(Debug)]
pub(super) enum Part {
    /// A character of a set.
    One(Set),
    /// A place.
    At(Place),
    /// One after another; none is found everywhere.
    All(Vec<Part>),
    /// The first of them that goes on to be found.
    Either(Vec<Part>),
    /// So many times, as many as go on to be found when it is greedy, or as few.
    Many { part: Box<Part>, least: u32, most: Option<u32>, greedy: bool },
    /// What a group takes: which one, counting where each opens.
    Group(usize, Box<Part>),
}

impl Part {
    /// Whether it may be found with no character.
    pub fn may_be_empty(&self) -> bool {
        match self {
            Part::One(_) => false,
            Part::At(_) => true,
            Part::All(parts) => parts.iter().all(Part::may_be_empty),
            Part::Either(parts) => parts.iter().any(Part::may_be_empty),
            Part::Many { part, least, .. } => *least == 0 || part.may_be_empty(),
            Part::Group(_, part) => part.may_be_empty(),
        }
    }

    /// Whether it is found nowhere but where a text starts. What comes before a `^` takes nothing where it holds.
    pub fn is_at_start(&self) -> bool {
        match self {
            Part::At(place) => *place == Place::Start,
            Part::One(_) => false,
            Part::All(parts) => parts.iter().any(Part::is_at_start),
            Part::Either(parts) => !parts.is_empty() && parts.iter().all(Part::is_at_start),
            Part::Many { part, least, .. } => *least > 0 && part.is_at_start(),
            Part::Group(_, part) => part.is_at_start(),
        }
    }

    /// How many characters it takes at most; none of one that says no most.
    pub fn takes_most(&self) -> Option<usize> {
        match self {
            Part::One(_) => Some(1),
            Part::At(_) => Some(0),
            Part::All(parts) => parts.iter().map(Part::takes_most).sum(),
            Part::Either(parts) => parts.iter().map(Part::takes_most).try_fold(0, |most, part| Some(most.max(part?))),
            Part::Many { part, most, .. } => match (part.takes_most()?, most) {
                (0, _) => Some(0),
                (one, most) => Some(one * (*most)? as usize),
            },
            Part::Group(_, part) => part.takes_most(),
        }
    }

    // How many parts it is of, each counted for every time it is repeated.
    fn size(&self) -> u64 {
        match self {
            Part::One(_) | Part::At(_) => 1,
            Part::All(parts) => parts.iter().map(Part::size).fold(0, u64::saturating_add),
            Part::Either(parts) => parts.iter().map(|part| part.size().max(1)).fold(0, u64::saturating_add),
            Part::Many { part, least, most, .. } => {
                part.size().max(1).saturating_mul(most.unwrap_or(*least).max(1).into())
            }
            Part::Group(_, part) => part.size().saturating_add(1),
        }
    }
}

/// What a pattern is: its parts, and for each group whether it may take nothing, one that is not always gone through.
pub(super) struct Read {
    pub part: Part,
    pub groups: Vec<bool>,
}

struct Reader<'a> {
    chars: &'a [char],
    i: usize,
    any_case: bool,
    lines: bool,
    dot_all: bool,
    groups: Vec<bool>,
    deep: usize,
}

type Result<T> = std::result::Result<T, Mistake>;

/// The parts of a pattern.
///
/// # Errors
///
/// What is wrong in it, and where.
pub(super) fn read(source: &str) -> Result<Read> {
    let chars: Vec<char> = source.chars().collect();
    let mut reader =
        Reader { chars: &chars, i: 0, any_case: false, lines: false, dot_all: false, groups: Vec::new(), deep: 0 };
    reader.flags()?;
    let part = reader.either()?;
    if reader.see() == Some(')') {
        return Err(reader.mistake("a ) in a pattern closes nothing").help("write \\) for the character"));
    }
    let size = part.size();
    if size > PARTS_MOST {
        return Err(Mistake::at(0, format!("a pattern is of {PARTS_MOST} parts at most, and this one is of {size}"))
            .help("what is repeated counts for each time: say fewer times, or check the length apart, with length()"));
    }
    Ok(Read { part, groups: reader.groups })
}

impl Reader<'_> {
    fn see(&self) -> Option<char> {
        self.chars.get(self.i).copied()
    }

    fn sees(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(n, c)| self.chars.get(self.i + n) == Some(&c))
    }

    fn takes(&mut self, text: &str) -> bool {
        let sees = self.sees(text);
        if sees {
            self.i += text.chars().count();
        }
        sees
    }

    fn mistake(&self, reason: impl Into<String>) -> Mistake {
        Mistake::at(self.i, reason)
    }

    // The flags a pattern starts with, `(?im)`.
    fn flags(&mut self) -> Result<()> {
        let letters = self.flag_letters();
        if letters == 0 {
            return Ok(());
        }
        for at in self.i + 2..self.i + 2 + letters {
            match self.chars[at] {
                'i' => self.any_case = true,
                'm' => self.lines = true,
                's' => self.dot_all = true,
                other => {
                    return Err(Mistake::at(at, format!("(?{other}) is not a flag of a pattern")).help(
                        "a pattern knows (?i), in any case, (?m), ^ and $ at each line, and (?s), a . for the end of a \
                         line too",
                    ));
                }
            }
        }
        self.i += letters + 3;
        Ok(())
    }

    // How many letters the flags written here are of, `(?im)`: none when it is not flags that are.
    fn flag_letters(&self) -> usize {
        if !self.sees("(?") {
            return 0;
        }
        let letters = self.chars[self.i + 2..].iter().take_while(|c| c.is_ascii_alphabetic()).count();
        if self.chars.get(self.i + 2 + letters) == Some(&')') { letters } else { 0 }
    }

    fn either(&mut self) -> Result<Part> {
        let opened = self.groups.len();
        let first = self.all()?;
        if self.see() != Some('|') {
            return Ok(first);
        }
        let mut parts = vec![first];
        while self.takes("|") {
            parts.push(self.all()?);
        }
        self.may_take_nothing(opened);
        Ok(Part::Either(parts))
    }

    // The groups opened since so many were are not always gone through.
    fn may_take_nothing(&mut self, opened: usize) {
        self.groups[opened..].fill(true);
    }

    fn all(&mut self) -> Result<Part> {
        let mut parts = Vec::new();
        while let Some(c) = self.see() {
            if matches!(c, '|' | ')') {
                break;
            }
            let opened = self.groups.len();
            let part = self.one(c)?;
            let start = self.i;
            let Some((least, most)) = self.count()? else {
                parts.push(part);
                continue;
            };
            if c != '('
                && let Part::At(_) = part
            {
                return Err(Mistake::at(start, "a place in a pattern is not repeated")
                    .help("a repetition is of the part right before it: a character, a set, or a group"));
            }
            let greedy = self.greedy()?;
            if least == 0 {
                self.may_take_nothing(opened);
            }
            parts.push(Part::Many { part: part.into(), least, most, greedy });
        }
        Ok(if parts.len() == 1 { parts.remove(0) } else { Part::All(parts) })
    }

    // A part, before how many times it is said to be there.
    fn one(&mut self, c: char) -> Result<Part> {
        Ok(match c {
            '(' => return self.group(),
            '[' => Part::One(self.set()?),
            '*' | '+' | '?' => {
                return Err(self
                    .mistake(format!("a {c} in a pattern has nothing to repeat"))
                    .help(format!("write \\{c} for the character")));
            }
            '{' => return Err(self.no_count()),
            '^' | '$' => {
                self.i += 1;
                Part::At(match (c, self.lines) {
                    ('^', false) => Place::Start,
                    ('^', true) => Place::LineStart,
                    (_, false) => Place::End,
                    (_, true) => Place::LineEnd,
                })
            }
            '.' => {
                self.i += 1;
                Part::One(if self.dot_all { Set::every() } else { Set::one('\n').others() })
            }
            '\\' if matches!(self.chars.get(self.i + 1), Some('b' | 'B')) => {
                self.i += 2;
                Part::At(if self.chars[self.i - 1] == 'b' { Place::Edge } else { Place::NoEdge })
            }
            '\\' => Part::One(match self.escape(false)? {
                Escape::Char(c) => self.cased(Set::one(c)),
                Escape::Set(set) => set,
            }),
            c => {
                self.i += 1;
                Part::One(self.cased(Set::one(c)))
            }
        })
    }

    fn cased(&self, set: Set) -> Set {
        if self.any_case { set.any_case() } else { set }
    }

    fn no_count(&self) -> Mistake {
        self.mistake("a { in a pattern says how many times, as {3}, {2,}, or {2,5}").help("write \\{ for the character")
    }

    // Whether a part is there as many times as it can, past how many it says: as few with a `?`.
    fn greedy(&mut self) -> Result<bool> {
        let greedy = !self.takes("?");
        if matches!(self.see(), Some('*' | '+' | '?')) || self.see() == Some('{') && self.count_ahead() {
            return Err(self
                .mistake("a repetition in a pattern is not repeated itself")
                .help("write one of the two, or put the part and the first in (?: )"));
        }
        Ok(greedy)
    }

    // Whether a count is written here, `{2,5}`.
    fn count_ahead(&self) -> bool {
        let digits = self.chars[self.i + 1..].iter().take_while(|c| c.is_ascii_digit()).count();
        digits > 0 && matches!(self.chars.get(self.i + 1 + digits), Some('}' | ','))
    }

    // How many times the part before is there, when it says so.
    fn count(&mut self) -> Result<Option<(u32, Option<u32>)>> {
        let start = self.i;
        let count = match self.see() {
            Some('*') => (0, None),
            Some('+') => (1, None),
            Some('?') => (0, Some(1)),
            Some('{') => {
                let no_count = self.no_count();
                self.i += 1;
                let Some(least) = self.number()? else { return Err(no_count) };
                let most = if self.takes(",") { self.number()? } else { Some(least) };
                if self.see() != Some('}') {
                    return Err(no_count);
                }
                let written: String = self.chars[start..=self.i].iter().collect();
                if most.is_some_and(|most| most < least) {
                    return Err(Mistake::at(start, format!("{written} in a pattern goes from more times to fewer")));
                }
                if most == Some(0) {
                    return Err(Mistake::at(
                        start,
                        format!("{written} in a pattern leaves nothing of the part before it"),
                    ));
                }
                (least, most)
            }
            _ => return Ok(None),
        };
        self.i += 1;
        Ok(Some(count))
    }

    fn number(&mut self) -> Result<Option<u32>> {
        let start = self.i;
        while self.see().is_some_and(|c| c.is_ascii_digit()) {
            self.i += 1;
        }
        let written: String = self.chars[start..self.i].iter().collect();
        if written.is_empty() {
            return Ok(None);
        }
        match written.parse() {
            Ok(n) if n <= TIMES_MOST => Ok(Some(n)),
            _ => Err(Mistake::at(start, format!("a pattern repeats a part {TIMES_MOST} times at most"))
                .help("check the length apart, with length()")),
        }
    }

    fn group(&mut self) -> Result<Part> {
        let open = self.i;
        if self.deep == GROUPS_DEEP {
            return Err(self.mistake(format!("a group of a pattern is in others {GROUPS_DEEP} deep at most")));
        }
        let group = if self.takes("(?:") {
            None
        } else if self.sees("(?") {
            return Err(self.no_group());
        } else {
            self.i += 1;
            self.groups.push(false);
            Some(self.groups.len() - 1)
        };
        self.deep += 1;
        let part = self.either()?;
        self.deep -= 1;
        if !self.takes(")") {
            return Err(Mistake::at(open, "a ( in a pattern is not closed").help("write \\( for the character"));
        }
        Ok(match group {
            Some(n) => Part::Group(n, part.into()),
            None => part,
        })
    }

    // What a group that starts with `(?` is not.
    fn no_group(&self) -> Mistake {
        if self.flag_letters() > 0 {
            return self
                .mistake("a flag of a pattern is not at its start")
                .help("write it first, for all of the pattern, or both cases in a set, as [aA]");
        }
        if ["(?=", "(?!", "(?<=", "(?<!"].iter().any(|start| self.sees(start)) {
            return self
                .mistake("a pattern does not look ahead or behind")
                .help("find what is around too, with what is wanted in a group, or ask matches of two patterns");
        }
        if ["(?<", "(?P", "(?'"].iter().any(|start| self.sees(start)) {
            return self.mistake("a group of a pattern has no name").help(
                "write ( ), and name what it takes where it is found: for (key, value) in text.find_all(r\"(\\w+)=(\\d+)\")",
            );
        }
        self.mistake("a group of a pattern starts with ( or with (?:").help("write \\( for the character")
    }

    // A character written after a `\`, or a set of them. In a set, `-` and `]` are written so too.
    fn escape(&mut self, in_set: bool) -> Result<Escape> {
        let start = self.i;
        self.i += 1;
        let Some(c) = self.see() else {
            return Err(Mistake::at(start, "a pattern ends with a \\").help("write \\\\ for the character"));
        };
        self.i += 1;
        let not = |set: Set, not: char| Escape::Set(if c == not { set.others() } else { set });
        Ok(match c {
            'd' | 'D' => not(Set::digits(), 'D'),
            'w' | 'W' => not(Set::word(), 'W'),
            's' | 'S' => not(Set::spaces(), 'S'),
            'p' | 'P' => not(self.kind(start)?, 'P'),
            'n' => Escape::Char('\n'),
            't' => Escape::Char('\t'),
            'r' => Escape::Char('\r'),
            'u' if self.see() == Some('{') => Escape::Char(self.code(start)?),
            c if c.is_ascii_punctuation() || c == ' ' => Escape::Char(c),
            c => {
                let help = match c {
                    'A' => "write ^, the start of the text",
                    'z' | 'Z' => "write $, the end of the text",
                    '1'..='9' => {
                        "a pattern does not ask again for what a group took: take both, and compare them with =="
                    }
                    'x' | 'u' => "a character by its number is \\u{e9}",
                    'b' | 'B' if in_set => "\\b is a place, and a set is of characters",
                    _ => {
                        "a pattern knows \\d, \\w, \\s, \\p{L}, \\b, \\n, \\t, \\r, and \\u{e9}, and a \\ before a sign"
                    }
                };
                return Err(Mistake::at(start, format!("\\{c} is not an escape of a pattern")).help(help));
            }
        })
    }

    // What `\p{…}` names, past its `p`.
    fn kind(&mut self, start: usize) -> Result<Set> {
        let name: Option<String> = (self.see() == Some('{'))
            .then(|| self.chars[self.i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric()).collect());
        let named = NAMED.iter().find(|(named, _)| {
            name.as_deref() == Some(*named) && self.chars.get(self.i + 1 + named.len()) == Some(&'}')
        });
        let Some((name, kinds)) = named else {
            return Err(Mistake::at(
                start,
                "a kind of character of a pattern is one of \\p{L}, a letter, \\p{Lu}, a \
                capital one, \\p{Ll}, a small one, \\p{M}, a mark of one, \\p{N}, a number, \\p{Nd}, a digit, \
                \\p{P}, punctuation, and \\p{S}, a sign",
            )
            .help("a script is written as its letters: [α-ωά-ώ]"));
        };
        self.i += name.len() + 2;
        Ok(self.cased(Set::kinds(kinds)))
    }

    // The character of `\u{e9}`, past its `u`.
    fn code(&mut self, start: usize) -> Result<char> {
        self.i += 1;
        let digits: String = self.chars[self.i..].iter().take_while(|c| c.is_ascii_hexdigit()).collect();
        self.i += digits.len();
        let code = u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32);
        match code {
            Some(c) if self.takes("}") => Ok(c),
            _ => Err(Mistake::at(start, "a character by its number is written \\u{e9}, up to \\u{10ffff}")),
        }
    }

    // `[a-z_]`, or `[^a-z_]`, every other character.
    fn set(&mut self) -> Result<Set> {
        let open = self.i;
        self.i += 1;
        let not = self.takes("^");
        let mut ranges = Vec::new();
        let mut first = true;
        loop {
            let start = self.i;
            match self.see() {
                None => {
                    return Err(Mistake::at(open, "a [ in a pattern is not closed").help("write \\[ for the character"));
                }
                Some(']') if first => {
                    return Err(Mistake::at(open, "a set of a pattern is empty").help("write \\] for the character"));
                }
                Some(']') => break,
                Some('[') => {
                    return Err(self.mistake("a [ in a set of a pattern is written \\[").help(
                        "a set is not in another: write what both hold in one, and \\p{L}, \\d, or \\s for a kind",
                    ));
                }
                Some(_) => {}
            }
            first = false;
            let from = match self.of_set()? {
                Escape::Set(set) => {
                    ranges.extend_from_slice(set.ranges());
                    // What follows a kind of character is no range, so a `-` there is one.
                    if self.sees("-") && !self.sees("-]") {
                        return Err(Mistake::at(start, "a range of a set goes from one character to another")
                            .help("write \\- for the character"));
                    }
                    continue;
                }
                Escape::Char(c) => c,
            };
            if !self.sees("-") || self.sees("-]") {
                ranges.push((from.into(), from.into()));
                continue;
            }
            self.i += 1;
            let to = match self.see() {
                Some('[') | None => continue,
                Some(_) => self.of_set()?,
            };
            let Escape::Char(to) = to else {
                return Err(Mistake::at(start, "a range of a set goes from one character to another")
                    .help("write \\- for the character"));
            };
            if to < from {
                return Err(Mistake::at(start, format!("{from}-{to} in a set of a pattern goes backward"))
                    .help(format!("write {to}-{from}, or \\- for the character")));
            }
            ranges.push((from.into(), to.into()));
        }
        self.i += 1;
        let set = self.cased(Set::of(ranges));
        Ok(if not { set.others() } else { set })
    }

    // One of the characters of a set, or a kind of them.
    fn of_set(&mut self) -> Result<Escape> {
        match self.see() {
            Some('\\') => self.escape(true),
            c => {
                self.i += 1;
                Ok(Escape::Char(c.unwrap_or_default()))
            }
        }
    }
}

enum Escape {
    Char(char),
    Set(Set),
}
