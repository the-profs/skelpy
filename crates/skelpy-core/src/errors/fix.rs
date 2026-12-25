//! The edits of a mistake the compiler is sure how to mend, checked against the text of its file. An edit is given only
//! when the file holds, at that place, what the compiler expects there; anything else gives no edit.

use super::render::place;
use super::{CompileError, Replace};

/// An edit: lines and columns from 1, the end the first character after what is replaced; `file` is the file it is in
/// when it is not the mistake's own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    /// The line it starts on.
    pub line: u32,
    /// The column it starts at.
    pub col: u32,
    /// The line it ends on.
    pub end_line: u32,
    /// The column after its end.
    pub end_col: u32,
    /// What is put there.
    pub text: String,
    /// The file, when it is not the mistake's.
    pub file: Option<String>,
}

/// A fix: what it does, and its edits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fix {
    /// What it does, for a person.
    pub title: String,
    /// Its edits.
    pub edits: Vec<Edit>,
}

fn word_char(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
}

// Where `old` stands on the line as a whole word: at the column, or else once after it, and not twice. A sign, as the
// `<` of `List<Order>`, stands where it is, whatever is next to it.
fn word_at(line: &[char], col: usize, old: &[char]) -> Option<usize> {
    let edge =
        |at: Option<usize>, inner: char| !word_char(Some(inner)) || !word_char(at.and_then(|at| line.get(at).copied()));
    let whole = |at: usize| {
        line.get(at..at + old.len()) == Some(old)
            && edge(at.checked_sub(1), old[0])
            && edge(Some(at + old.len()), old[old.len() - 1])
    };
    let start = col.saturating_sub(1);
    if whole(start) {
        return Some(start);
    }
    let found: Vec<usize> = (start..line.len()).filter(|at| whole(*at)).collect();
    (found.len() == 1).then(|| found[0])
}

fn edit_of(replace: &Replace, lines: Option<&[String]>, file: Option<&String>) -> Option<(Edit, String)> {
    let lines = lines?;
    match replace {
        Replace::Line(span) => {
            // An import or a use that is whole on its line, and nothing else there.
            let line: Vec<char> = lines.get(span.line as usize - 1)?.chars().collect();
            let split = (span.col as usize - 1).min(line.len());
            let before: String = line[..split].iter().collect();
            let rest: String = line[split..].iter().collect();
            let starts = ["import", "use"].iter().any(|word| {
                rest.strip_prefix(word).is_some_and(|after| after.starts_with(|c: char| c.is_whitespace()))
            });
            if !before.trim().is_empty() || !starts || rest.contains('{') != rest.contains('}') || rest.contains("//") {
                return None;
            }
            let last = span.line as usize == lines.len();
            let width = u32::try_from(line.len()).ok()?;
            let edit = if last {
                Edit {
                    line: span.line,
                    col: 1,
                    end_line: span.line,
                    end_col: width + 1,
                    text: String::new(),
                    file: None,
                }
            } else {
                Edit { line: span.line, col: 1, end_line: span.line + 1, end_col: 1, text: String::new(), file: None }
            };
            Some((edit, format!("take away `{}`", rest.trim())))
        }
        Replace::Text { span, old, text, short } => {
            let line: Vec<char> = lines.get(span.line as usize - 1)?.chars().collect();
            let choices = std::iter::once((old.clone(), text.clone())).chain(short.clone());
            for (old, text) in choices {
                let wanted: Vec<char> = old.chars().collect();
                let Some(at) = word_at(&line, span.col as usize, &wanted) else { continue };
                let at = u32::try_from(at).ok()?;
                let width = u32::try_from(wanted.len()).ok()?;
                let change = if text.is_empty() {
                    format!("take away `{}`", old.trim_matches([',', ' ']))
                } else {
                    format!("`{old}` to `{text}`")
                };
                let title = change + &file.as_ref().map_or_else(String::new, |file| format!(" in {file}"));
                let edit = Edit {
                    line: span.line,
                    col: at + 1,
                    end_line: span.line,
                    end_col: at + 1 + width,
                    text,
                    file: file.cloned(),
                };
                return Some((edit, title));
            }
            None
        }
    }
}

/// The fix of one mistake, when every edit it asks for holds in its file; none otherwise. `lines_of` gives the lines of
/// a file of the program by the name its places carry, the entry's for none; `entry` is the entry as who asked named it, and
/// so is the file of an edit that is not in the file of its mistake.
pub fn fix_of(
    error: &CompileError,
    lines_of: &dyn Fn(Option<&str>) -> Option<Vec<String>>,
    entry: &str,
) -> Option<Fix> {
    if error.replace.is_empty() {
        return None;
    }
    let mut made = Vec::new();
    for replace in &error.replace {
        let (Replace::Text { span, .. } | Replace::Line(span)) = replace;
        let file = span.file();
        let other = if file == error.span.file() { None } else { Some(place(entry, file)) };
        made.push(edit_of(replace, lines_of(file).as_deref(), other.as_ref())?);
    }
    let title = made.iter().map(|(_, title)| title.as_str()).collect::<Vec<_>>().join(", ");
    Some(Fix { title, edits: made.into_iter().map(|(edit, _)| edit).collect() })
}

/// The text with the edits made. Edits that overlap are not both made: the first of them is, and the others wait for
/// the next check, which finds again what they mend.
#[must_use]
pub fn apply_edits(text: &str, edits: &[Edit]) -> (String, Vec<Edit>) {
    let lines: Vec<Vec<char>> = text.split('\n').map(|line| line.chars().collect()).collect();
    let offset = |line: u32, col: u32| -> usize {
        lines.iter().take(line as usize - 1).map(|line| line.len() + 1).sum::<usize>() + col as usize - 1
    };
    let mut placed: Vec<(&Edit, usize, usize)> =
        edits.iter().map(|edit| (edit, offset(edit.line, edit.col), offset(edit.end_line, edit.end_col))).collect();
    placed.sort_by_key(|(_, from, _)| *from);
    let mut kept: Vec<(&Edit, usize, usize)> = Vec::new();
    for item in placed {
        if kept.last().is_none_or(|last| item.1 >= last.2) {
            kept.push(item);
        }
    }
    let mut out: Vec<char> = text.chars().collect();
    for (edit, from, to) in kept.iter().rev() {
        out.splice(*from..*to, edit.text.chars());
    }
    (out.into_iter().collect(), kept.into_iter().map(|(edit, _, _)| edit.clone()).collect())
}
