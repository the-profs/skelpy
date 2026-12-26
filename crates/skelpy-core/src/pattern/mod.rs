//! The patterns of a program, regular expressions: `r"(\d+)-(\d+)"`, read, and looked for in a text in a time that
//! grows with the text and never faster, whatever the pattern and whatever the text.

mod letters;
mod program;
mod read;
mod walk;

use program::Program;
use std::sync::{Mutex, PoisonError};
pub use walk::Spent;
use walk::{NOWHERE, Rows, Walk};

/// How many parts a pattern is of at most, each counted for every time it is repeated.
const PARTS_MOST: u64 = 2_000;
/// How many times a part is repeated at most, when it says how many.
const TIMES_MOST: u32 = 1_000;
/// In how many others a group is at most.
const GROUPS_DEEP: usize = 50;

/// A pattern, ready to be looked for.
#[derive(Debug)]
pub struct Pattern {
    program: Program,
    /// For each of its groups, whether it may take nothing.
    pub groups: Vec<bool>,
    // What was worked out of it in the last text, for the next one.
    rows: Mutex<Option<Rows>>,
}

/// What is wrong in a pattern.
#[derive(Debug, PartialEq, Eq)]
pub struct Mistake {
    /// How many characters are before it.
    pub at: usize,
    /// What it is.
    pub reason: String,
    /// What to write.
    pub help: Option<String>,
}

impl Mistake {
    fn at(at: usize, reason: impl Into<String>) -> Mistake {
        Mistake { at, reason: reason.into(), help: None }
    }

    fn help(mut self, help: impl Into<String>) -> Mistake {
        self.help = Some(help.into());
        self
    }
}

/// A match of a pattern in a text.
pub struct Found<'a> {
    text: &'a str,
    /// Its first byte.
    pub start: usize,
    /// The one after its last.
    pub end: usize,
    marks: &'a [usize],
}

impl<'a> Found<'a> {
    /// All that it takes.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text[self.start..self.end]
    }

    /// What each group takes; none for one the match does not go through.
    pub fn groups(&self) -> impl Iterator<Item = Option<&'a str>> {
        self.marks.as_chunks::<2>().0.iter().map(|[start, end]| (*end != NOWHERE).then(|| &self.text[*start..*end]))
    }
}

impl Pattern {
    /// Reads a pattern, to be found anywhere in a text, or to be all of it.
    ///
    /// # Errors
    ///
    /// What is wrong in it.
    pub fn read(source: &str, whole: bool) -> Result<Pattern, Mistake> {
        let read = read::read(source)?;
        Ok(Pattern { program: Program::of(&read.part, whole), groups: read.groups, rows: Mutex::default() })
    }

    /// Whether it is in a text, or is all of it. Its steps are taken from those left.
    ///
    /// # Errors
    ///
    /// More steps than are left.
    pub fn is_in(&self, text: &str, left: &mut u64) -> Result<bool, Spent> {
        self.with_rows(|rows| walk::is_in(&self.program, rows, text, left))
    }

    /// Each match in a text, from the first, until one is the last wanted: each is of what the one before leaves. Its
    /// steps are taken from those left.
    ///
    /// # Errors
    ///
    /// More steps than are left.
    pub fn each(&self, text: &str, left: &mut u64, mut found: impl FnMut(&Found<'_>) -> bool) -> Result<(), Spent> {
        self.with_rows(|rows| {
            let mut walk = Walk::of(&self.program, rows, text, 2 * self.groups.len(), left)?;
            while let Some((start, end)) = walk.find(left)? {
                if !found(&Found { text, start, end, marks: &walk.marks }) {
                    break;
                }
            }
            Ok(())
        })
    }

    // What was worked out before is taken, and given back after; a text read at the same time works it out for itself.
    fn with_rows<T>(&self, read: impl FnOnce(&mut Rows) -> T) -> T {
        let kept = || self.rows.lock().unwrap_or_else(PoisonError::into_inner);
        let mut rows = kept().take().unwrap_or_default();
        let made = read(&mut rows);
        *kept() = Some(rows);
        made
    }
}
