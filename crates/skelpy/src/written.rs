//! How a file writes a declaration: the lines it takes, and the comment just above them, which is what `skelpy move` and
//! `skelpy check --fix` carry with it, and what `skelpy doc` says of it.

use skelpy_core::syntax::ast::{Item, Lines};

/// The lines a declaration takes in its file, counted from 0, the first and the last.
pub fn own_lines(item: &Item) -> (usize, usize) {
    let Lines { first, last } = item.lines;
    (first.saturating_sub(1) as usize, last.saturating_sub(1) as usize)
}

/// The same lines, from the first of the comment just above them when it has one.
pub fn all_lines<L: AsRef<str>>(lines: &[L], item: &Item) -> (usize, usize) {
    let (first, last) = own_lines(item);
    let comments = lines[..first].iter().rev().take_while(|line| comment(line.as_ref()).is_some());
    (first - comments.count(), last)
}

/// What a line that is a comment says, without its `//` and the space after it; none of any other line.
pub fn comment(line: &str) -> Option<&str> {
    let said = line.trim().strip_prefix("//")?;
    Some(said.strip_prefix(' ').unwrap_or(said))
}
