//! A mistake in a program: what is wrong, where, what to try, and the edit that does it when the compiler is sure.

pub mod diagnostics;
pub mod fix;
pub mod foreign;
pub mod kinds;
pub mod render;
pub mod suggest;

use std::fmt;
use std::sync::Arc;

/// A place in a file: its line and its column, from 1, the column counted as JavaScript counts a text, in UTF-16 units,
/// so a place is the same in every build; and the file, when it is not the program's own.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1.
    pub col: u32,
    // Each expression of a program has its place, so what the places of a text have alike is kept once for all of them.
    text: Option<Arc<Text>>,
}

// The text that a place is in: its file, when it is named, and which version of a pure that is written once for each
// kind, from 1; 0 in the program as it is written.
#[derive(Debug, PartialEq, Eq, Hash)]
struct Text {
    file: Option<Arc<str>>,
    version: u32,
}

impl Span {
    /// No place.
    pub const NONE: Span = Span { line: 0, col: 0, text: None };

    /// A place in the file named, or in the program's own.
    #[must_use]
    pub fn at(line: u32, col: u32, file: Option<&Arc<str>>) -> Span {
        let text = file.map(|file| Arc::new(Text { file: Some(file.clone()), version: 0 }));
        Span { line, col, text }
    }

    /// Another place of the same text.
    #[must_use]
    pub fn to(&self, line: u32, col: u32) -> Span {
        Span { line, col, text: self.text.clone() }
    }

    /// The file the place is in, when it is named.
    #[must_use]
    pub fn file(&self) -> Option<&str> {
        self.text.as_ref()?.file.as_deref()
    }

    /// Which version of a pure that is written once for each kind the place is in, from 1; 0 in the program as it is
    /// written.
    #[must_use]
    pub fn version(&self) -> u32 {
        self.text.as_ref().map_or(0, |text| text.version)
    }

    /// The same place in a version of the pure that it is in, or, with 0, as it is written.
    #[must_use]
    pub fn in_version(&self, version: u32) -> Span {
        let file = self.text.as_ref().and_then(|text| text.file.clone());
        let named = version > 0 || file.is_some();
        Span { line: self.line, col: self.col, text: named.then(|| Arc::new(Text { file, version })) }
    }

    /// The line of the place, as a mistake at another says it: `line 4`, with its file when it is not the same.
    #[must_use]
    pub fn said_from(&self, from: &Span) -> String {
        match self.file() {
            file if file == from.file() => format!("line {}", self.line),
            Some(file) => format!("line {} of {file}", self.line),
            None => format!("line {} of the program's file", self.line),
        }
    }
}

/// A change the compiler is sure of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Replace {
    /// The text `old`, at the place or once on its line after it, becomes `text`, or else `short` when the file writes
    /// the name shorter.
    Text {
        /// Where.
        span: Span,
        /// What is there.
        old: String,
        /// What it becomes.
        text: String,
        /// The shorter name and what it becomes, as a module writes its own names.
        short: Option<(String, String)>,
    },
    /// The line the place starts, taken away, when that line holds an import or a `use` whole.
    Line(Span),
}

/// A mistake, or several found in one pass, which read as the first of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    /// The message without the place.
    pub reason: String,
    /// Where it is.
    pub span: Span,
    /// What to try, when the compiler can tell.
    pub help: Option<String>,
    /// The edit that does it, when the compiler is sure.
    pub replace: Vec<Replace>,
    /// Every mistake found in the pass, this one first, when there are more than one.
    pub all: Vec<CompileError>,
}

impl CompileError {
    /// A mistake.
    #[must_use]
    pub fn new(span: Span, reason: impl Into<String>) -> CompileError {
        CompileError { reason: reason.into(), span, help: None, replace: Vec::new(), all: Vec::new() }
    }

    /// A mistake with what to try.
    #[must_use]
    pub fn help(mut self, help: impl Into<String>) -> CompileError {
        self.help = Some(help.into());
        self
    }

    /// Several mistakes, read as the first.
    #[must_use]
    pub fn many(all: Vec<CompileError>) -> CompileError {
        let mut first = all[0].clone();
        first.all = all;
        first
    }

    /// Each mistake of a pass: this one alone, or all those it reads as the first of.
    #[must_use]
    pub fn each(&self) -> &[CompileError] {
        if self.all.is_empty() { std::slice::from_ref(self) } else { &self.all }
    }

    /// Each mistake of a pass, to keep.
    #[must_use]
    pub fn into_each(self) -> Vec<CompileError> {
        if self.all.is_empty() { vec![self] } else { self.all }
    }
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = self.span.file() {
            write!(f, "{file}:")?;
        }
        write!(f, "{}:{}: {}", self.span.line, self.span.col, self.reason)
    }
}

impl std::error::Error for CompileError {}

/// An import that nothing in its file uses: the names it brings that are not used, and the mistake that says so.
#[derive(Clone, Debug)]
pub struct Unused {
    /// The names, as the file writes them.
    pub names: Vec<String>,
    /// The mistake.
    pub err: CompileError,
}

/// The mistakes a pass finds, gathered so that one mistake does not hide the others.
#[derive(Debug, Default)]
pub struct Found(Vec<CompileError>);

impl Found {
    /// A mistake.
    pub fn push(&mut self, err: CompileError) {
        self.0.extend(err.into_each());
    }

    /// A mistake at a place, with what to try when there is something.
    pub fn err(&mut self, span: &Span, reason: impl Into<String>, help: Option<String>) {
        let mut err = CompileError::new(span.clone(), reason);
        err.help = help;
        self.0.push(err);
    }

    /// What a check found, kept.
    pub fn attempt(&mut self, found: Result<()>) {
        if let Err(err) = found {
            self.push(err);
        }
    }

    /// What a pass finds of a program that has mistakes already, of an earlier pass: those that stand on their own, and
    /// not one on the line of another, nor what may be so only because of one, a kind that nothing says, a purpose
    /// that nothing is kept for, or a name that was told of.
    pub fn beside(&mut self, found: Result<()>) {
        let Err(err) = found else { return };
        if self.0.is_empty() {
            return self.push(err);
        }
        let place = |err: &CompileError| (err.span.file().map(str::to_string), err.span.line);
        let places: Vec<_> = self.0.iter().map(place).collect();
        let is_told = |name: &str| self.0.iter().any(|err| err.reason.split(' ').any(|word| word == name));
        let is_own = |err: &CompileError| {
            let may_follow = match kinds::kind_of(&err.reason) {
                Some("kind-unknown" | "purpose") => true,
                Some("unknown-name") => err.reason.rsplit(' ').next().is_some_and(is_told),
                _ => false,
            };
            !may_follow && !places.contains(&place(err))
        };
        let own: Vec<CompileError> = err.into_each().into_iter().filter(is_own).collect();
        self.0.extend(own);
    }

    /// The imports that nothing uses, beside what else is found: not one that is a mistake itself, nor one whose name
    /// another mistake is a slip of, which is used there. The edit that takes one away is sure only in a file with no
    /// other mistake.
    pub fn unused(&mut self, imports: Vec<Unused>) {
        let mut left = Vec::new();
        for Unused { names, mut err } in imports {
            let mut others = self.0.iter().filter(|other| other.span.file() == err.span.file()).peekable();
            if others.peek().is_some() {
                err.replace.clear();
            }
            let meant = |other: &CompileError| {
                let writes = |edit: &Replace| matches!(edit, Replace::Text { text, .. } if names.contains(text));
                other.span == err.span || other.replace.iter().any(writes)
            };
            if !others.any(meant) {
                left.push(err);
            }
        }
        self.0.extend(left);
    }

    /// Whether nothing is found yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every mistake, as it was found.
    #[must_use]
    pub fn all(self) -> Vec<CompileError> {
        self.0
    }

    /// Every mistake found, each once, as one: the first, holding them all, those of a file together and in the order
    /// of its lines, and those of a line as they were found: what a mistake leaves unknown is said after it.
    ///
    /// # Errors
    ///
    /// When there is one.
    pub fn settle(&mut self) -> Result<()> {
        if self.0.is_empty() {
            return Ok(());
        }
        let mut seen = std::collections::HashSet::new();
        let mut all: Vec<CompileError> = std::mem::take(&mut self.0)
            .into_iter()
            .filter(|err| seen.insert((err.span.clone(), err.reason.clone())))
            .collect();
        let mut files: Vec<Option<String>> = Vec::new();
        for err in &all {
            if !files.iter().any(|file| file.as_deref() == err.span.file()) {
                files.push(err.span.file().map(str::to_string));
            }
        }
        all.sort_by_key(|err| (files.iter().position(|file| file.as_deref() == err.span.file()), err.span.line));
        Err(if all.len() == 1 { all.remove(0) } else { CompileError::many(all) })
    }
}

/// What reading a program gives, or the mistake that stops it.
pub type Result<T> = std::result::Result<T, CompileError>;

/// A mistake at a place, as an `Err`.
///
/// # Errors
///
/// Always: it is the mistake.
pub fn fail<T>(span: &Span, reason: impl Into<String>) -> Result<T> {
    Err(CompileError::new(span.clone(), reason))
}

/// A mistake at a place, with what to try, as an `Err`.
///
/// # Errors
///
/// Always: it is the mistake.
pub fn fail_help<T>(span: &Span, reason: impl Into<String>, help: impl Into<String>) -> Result<T> {
    Err(CompileError::new(span.clone(), reason).help(help))
}
