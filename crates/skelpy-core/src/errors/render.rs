//! A mistake as a person reads it: where it is, the line, a mark under the word, and what to try.
//!
//! ```text
//! error: Item has no field lable
//!   --> shop.sky:6:46
//!    |
//!  6 |   items[caller] <- Item { id: caller, lable: label }
//!    |                                       ^^^^^
//!    = help: did you mean `label`?
//! ```

use super::fix::fix_of;
use super::kinds::kind_of;
use super::{CompileError, Span};

/// Where a person reads the page of a kind of mistake, and how a fix is made: `skelpy explain` and
/// `skelpy check --fix` on the command line, the documentation an agent asks for through `skelpy mcp`.
pub struct Pointers {
    /// Where the page of a kind is read.
    pub see: fn(&str) -> String,
    /// How a fix is made.
    pub fix: &'static str,
}

/// The pointers of the command line.
pub const COMMAND: Pointers =
    Pointers { see: |kind| format!("skelpy explain {kind}"), fix: "skelpy check --fix makes it" };

/// The pointers of an agent, which reads a page through `get_documentation` and makes a fix from the edits `check` gives.
pub const AGENT: Pointers =
    Pointers { see: |kind| format!("get_documentation errors/{kind}"), fix: "check gives the edits" };

/// Where a file of a program is, as who asked for the program named it: `entry`, the program's own file as they gave
/// it, for none, and any other beside it, so every place of a mistake is found from the same folder.
#[must_use]
pub fn place(entry: &str, file: Option<&str>) -> String {
    let (Some(file), Some(at)) = (file, entry.rfind(['/', '\\'])) else { return file.unwrap_or(entry).to_string() };
    // A package beside the program is named from the program's folder, `../ui/Tag.skyview`.
    let (mut folder, mut file) = (&entry[..at], file);
    while let Some(rest) = file.strip_prefix("../") {
        let up = folder.rfind(['/', '\\']).unwrap_or(0);
        if folder.is_empty() || matches!(&folder[up..], ".." | "/.." | "." | "/.") {
            break;
        }
        (folder, file) = (&folder[..up], rest);
        if folder.is_empty() {
            return if entry.starts_with('/') { format!("/{file}") } else { file.to_string() };
        }
    }
    format!("{folder}/{file}")
}

// What is said, an error or a note, where, and the line with a mark under its word.
fn marked(
    level: &str,
    reason: &str,
    span: &Span,
    program_file: &str,
    lines_of: &dyn Fn(Option<&str>) -> Option<Vec<String>>,
) -> Vec<String> {
    let file = place(program_file, span.file());
    let lines = lines_of(span.file());
    let pad = pad_of(span);
    let mut out = vec![format!("{level}: {reason}"), format!("{pad}--> {file}:{}:{}", span.line, span.col)];
    let text = lines.as_ref().and_then(|lines| lines.get((span.line as usize).wrapping_sub(1)));
    if let Some(text) = text {
        let shown = text.replace('\t', " ").trim_end().to_string();
        let from: String = shown.chars().skip(span.col as usize - 1).collect();
        // The point of a number is part of it, `1.5`.
        let number = from.starts_with(|c: char| c.is_ascii_digit());
        let word = from
            .char_indices()
            .take_while(|(at, c)| {
                c.is_ascii_alphanumeric()
                    || *c == '_'
                    || (number && *c == '.' && from[at + 1..].starts_with(|c: char| c.is_ascii_digit()))
            })
            .count()
            .max(1);
        out.push(format!("{pad} |"));
        out.push(format!("{} | {shown}", span.line));
        out.push(format!("{pad} | {}{}", " ".repeat(span.col as usize - 1), "^".repeat(word)));
    }
    out
}

// As wide as the number of a line.
fn pad_of(span: &Span) -> String {
    " ".repeat(span.line.to_string().len())
}

/// A line of a program that did not hold as it ran, as a person reads it: why, where, and what was found there.
#[must_use]
pub fn render_found(
    reason: &str,
    span: &Span,
    found: &[String],
    file: &str,
    lines_of: &dyn Fn(Option<&str>) -> Option<Vec<String>>,
) -> String {
    with_found("error", reason, span, found, file, lines_of)
}

/// A line of a program that is right, and of which something is to be known, as a person reads it.
#[must_use]
pub fn render_note(
    reason: &str,
    span: &Span,
    found: &[String],
    file: &str,
    lines_of: &dyn Fn(Option<&str>) -> Option<Vec<String>>,
) -> String {
    with_found("note", reason, span, found, file, lines_of)
}

fn with_found(
    level: &str,
    reason: &str,
    span: &Span,
    found: &[String],
    file: &str,
    lines_of: &dyn Fn(Option<&str>) -> Option<Vec<String>>,
) -> String {
    let mut out = marked(level, reason, span, file, lines_of);
    let pad = pad_of(span);
    out.extend(found.iter().map(|one| format!("{pad} = {one}")));
    out.join("\n")
}

fn one(
    error: &CompileError,
    program_file: &str,
    lines_of: &dyn Fn(Option<&str>) -> Option<Vec<String>>,
    pointers: &Pointers,
) -> String {
    let mut out = marked("error", &error.reason, &error.span, program_file, lines_of);
    let pad = pad_of(&error.span);
    if let Some(help) = &error.help {
        out.push(format!("{pad} = help: {help}"));
    }
    if let Some(fix) = fix_of(error, lines_of, program_file) {
        out.push(format!("{pad} = fix: {}; {}", fix.title, pointers.fix));
    }
    if let Some(kind) = kind_of(&error.reason) {
        out.push(format!("{pad} = see: {}", (pointers.see)(kind)));
    }
    out.join("\n")
}

/// Every mistake of an error, each as a person reads it, and how many when they are more than one. `lines_of` gives
/// the lines of a file by the name its places carry, the program's own for none.
#[must_use]
pub fn render_errors(
    error: &CompileError,
    file: &str,
    lines_of: &dyn Fn(Option<&str>) -> Option<Vec<String>>,
    pointers: &Pointers,
) -> String {
    let all = error.each();
    let body = all.iter().map(|item| one(item, file, lines_of, pointers)).collect::<Vec<_>>().join("\n\n");
    if all.len() > 1 { format!("{body}\n\n{} errors", all.len()) } else { body }
}
