//! A mistake in a program: what is wrong, where, what to try, and the edit that does it when the compiler is sure.

pub mod fix;
pub mod kinds;
pub mod render;
pub mod suggest;

use std::fmt;
use std::sync::Arc;

/// A place in a file: its line and its column, from 1, the column counted as JavaScript counts a text, in UTF-16 units,
/// so a place is the same in every build; and the file, when it is not the program's own.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span {
    /// The line, from 1.
    pub line: u32,
    /// The column, from 1.
    pub col: u32,
    /// The file the place is in, when it is named.
    pub file: Option<Arc<str>>,
}

impl Span {
    /// A place in the file named, or in the program's own.
    #[must_use]
    pub fn at(line: u32, col: u32, file: Option<&Arc<str>>) -> Span {
        Span { line, col, file: file.cloned() }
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
}

impl fmt::Display for CompileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(file) = &self.span.file {
            write!(f, "{file}:")?;
        }
        write!(f, "{}:{}: {}", self.span.line, self.span.col, self.reason)
    }
}

impl std::error::Error for CompileError {}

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
