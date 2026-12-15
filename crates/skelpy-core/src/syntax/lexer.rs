//! The words, numbers, texts, and symbols of a program, each at its place.

use crate::errors::{CompileError, Result, Span};
use std::sync::Arc;

/// A token.
#[derive(Clone, Debug, PartialEq)]
pub struct Tok {
    /// Where it starts.
    pub span: Span,
    /// What it is.
    pub kind: TokKind,
}

/// The kinds of a token.
#[derive(Clone, Debug, PartialEq)]
pub enum TokKind {
    /// A name.
    Id(String),
    /// A word of the language.
    Kw(String),
    /// A whole number, at most what an `Int` holds.
    Num(i64),
    /// A text: as written, its parts, and the line it ends on, as a text may run over lines.
    Str {
        /// The text with its holes written back.
        s: String,
        /// Its parts.
        parts: Vec<StrPart>,
        /// The line it ends on.
        end: u32,
    },
    /// A symbol, one or two characters.
    Sym(String),
    /// The end of the text.
    Eof,
}

/// A part of a text: what is written, or a hole, at its own place in the file.
#[derive(Clone, Debug, PartialEq)]
pub enum StrPart {
    /// Text.
    Lit(String),
    /// A hole, lexed again at its place.
    Hole {
        /// What it holds.
        src: String,
        /// Where it starts.
        span: Span,
    },
}

/// The words of the language, which are never names.
pub const KEYWORDS: &[&str] = &[
    "shared",
    "local",
    "presence",
    "secret",
    "pure",
    "effect",
    "view",
    "message",
    "screen",
    "sees",
    "flow",
    "if",
    "else",
    "for",
    "in",
    "preview",
    "tell",
    "live",
    "test",
    "expect",
    "history",
    "session",
    "close",
    "as",
    "not",
    "and",
    "or",
    "true",
    "false",
    "allow",
    "anyone",
    "reject",
    "record",
    "let",
    "drop",
    "export",
    "use",
    "component",
    "forgotten",
    "failure",
    "enum",
    "migrate",
    "personal",
    "none",
    "some",
    "is",
    "after",
    "stop",
    "every",
    "gate",
    "forget",
    "declassify",
    "replica",
    "go",
    "back",
    "pending",
];

/// The words of a screen of nodes, which are names everywhere else.
pub const UI_WORDS: &[&str] = &["column", "row", "text", "button", "input", "scroll", "table", "cell", "layer", "form"];

/// The words of a program from `source`, from the place `at`, in `file` when it is not the program's own.
///
/// # Errors
///
/// A text that is not closed, an escape that is not one, a brace of a text that does not pair, or a number larger
/// than an `Int` holds.
#[allow(clippy::too_many_lines)]
pub fn lex(source: &str, file: Option<&Arc<str>>, at: Option<&Span>) -> Result<Vec<Tok>> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    let mut line = at.map_or(1, |at| at.line);
    let mut col = at.map_or(1, |at| at.col);
    let span = |line: u32, col: u32| Span::at(line, col, file);
    // A column is counted in UTF-16 units, as JavaScript counts one.
    let bump = |ch: char, line: &mut u32, col: &mut u32| {
        if ch == '\n' {
            *line += 1;
            *col = 1;
        } else {
            *col += u32::try_from(ch.len_utf16()).unwrap_or(1);
        }
    };
    while i < chars.len() {
        let ch = chars[i];
        if matches!(ch, ' ' | '\t' | '\r' | '\n') {
            bump(ch, &mut line, &mut col);
            i += 1;
            continue;
        }
        if ch == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                bump(chars[i], &mut line, &mut col);
                i += 1;
            }
            continue;
        }
        let start = span(line, col);
        if ch == '"' {
            i += 1;
            col += 1;
            let mut s = String::new();
            let mut lit = String::new();
            let mut parts = Vec::new();
            while i < chars.len() && chars[i] != '"' {
                let c = chars[i];
                if c == '\\' {
                    let n = chars.get(i + 1).copied();
                    let meant = match n {
                        Some('n') => '\n',
                        Some('t') => '\t',
                        Some(other @ ('\\' | '"' | '{' | '}')) => other,
                        _ => {
                            let shown = n.map(String::from).unwrap_or_default();
                            return Err(CompileError::new(
                                span(line, col),
                                format!(
                                    "\\{shown} is not an escape: a text knows \\n, \\t, \\\\, \\\", \\{{, and \\}}"
                                ),
                            ));
                        }
                    };
                    s.push(meant);
                    lit.push(meant);
                    bump('\\', &mut line, &mut col);
                    if let Some(n) = n {
                        bump(n, &mut line, &mut col);
                    }
                    i += 2;
                    continue;
                }
                if c == '{' {
                    // A hole runs to its closing brace, and is lexed again later at this place.
                    let open = span(line, col);
                    bump(c, &mut line, &mut col);
                    i += 1;
                    let from = span(line, col);
                    let mut depth = 1;
                    let mut src = String::new();
                    let mut quoted = false;
                    while i < chars.len() && chars[i] != '"' {
                        let d = chars[i];
                        // A text inside a hole has its quotes escaped, `"{name + \"!\"}"`: each `\"` stays two
                        // characters, a space before an opening quote and after a closing one, so a mistake in the
                        // hole is placed at its column in the file.
                        if d == '\\' && chars.get(i + 1) == Some(&'"') {
                            src.push_str(if quoted { "\" " } else { " \"" });
                            quoted = !quoted;
                            bump(d, &mut line, &mut col);
                            bump('"', &mut line, &mut col);
                            i += 2;
                            continue;
                        }
                        if d == '{' {
                            depth += 1;
                        }
                        if d == '}' {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        src.push(d);
                        bump(d, &mut line, &mut col);
                        i += 1;
                    }
                    if depth > 0 {
                        return Err(CompileError::new(open, "a { in a text is not closed")
                            .help("close it with }, or write \\{ for a brace"));
                    }
                    bump('}', &mut line, &mut col);
                    i += 1;
                    if !lit.is_empty() {
                        parts.push(StrPart::Lit(std::mem::take(&mut lit)));
                    }
                    s.push('{');
                    s.push_str(&src);
                    s.push('}');
                    parts.push(StrPart::Hole { src, span: from });
                    continue;
                }
                if c == '}' {
                    return Err(CompileError::new(span(line, col), "a } in a text closes nothing")
                        .help("write \\} for a brace"));
                }
                s.push(c);
                lit.push(c);
                bump(c, &mut line, &mut col);
                i += 1;
            }
            if chars.get(i) != Some(&'"') {
                return Err(CompileError::new(start, "unterminated string"));
            }
            i += 1;
            col += 1;
            if !lit.is_empty() {
                parts.push(StrPart::Lit(lit));
            }
            out.push(Tok { span: start, kind: TokKind::Str { s, parts, end: line } });
            continue;
        }
        if ch.is_ascii_digit() {
            let from = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                bump(chars[i], &mut line, &mut col);
                i += 1;
            }
            let digits: String = chars[from..i].iter().collect();
            let Ok(n) = digits.parse::<i64>() else {
                let shown = digits.trim_start_matches('0');
                return Err(CompileError::new(start, format!("{shown} is larger than an Int holds, {}", i64::MAX)));
            };
            out.push(Tok { span: start, kind: TokKind::Num(n) });
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let from = i;
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                bump(chars[i], &mut line, &mut col);
                i += 1;
            }
            let word: String = chars[from..i].iter().collect();
            let kind = if KEYWORDS.contains(&word.as_str()) { TokKind::Kw(word) } else { TokKind::Id(word) };
            out.push(Tok { span: start, kind });
            continue;
        }
        let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        if matches!(two.as_str(), "<-" | "->" | "==" | "!=" | "<=" | ">=") {
            bump(chars[i], &mut line, &mut col);
            bump(chars[i + 1], &mut line, &mut col);
            i += 2;
            out.push(Tok { span: start, kind: TokKind::Sym(two) });
            continue;
        }
        out.push(Tok { span: start, kind: TokKind::Sym(ch.to_string()) });
        bump(ch, &mut line, &mut col);
        i += 1;
    }
    out.push(Tok { span: span(line, col), kind: TokKind::Eof });
    Ok(out)
}

/// The text of a file as the compiler and a package's hash read it: without a byte order mark, and with every line
/// ending a `\n`.
#[must_use]
pub fn read_source(text: &str) -> String {
    let bare = text.strip_prefix('\u{feff}').unwrap_or(text);
    if bare.contains('\r') { bare.replace("\r\n", "\n").replace('\r', "\n") } else { bare.to_string() }
}

/// How tightly each operator binds: the parser reads by it, and `show` writes an expression back by it.
#[must_use]
pub fn prec(op: &str) -> Option<u8> {
    Some(match op {
        "or" => 1,
        "and" => 2,
        "==" | "!=" | "<" | ">" | "<=" | ">=" => 3,
        "+" | "-" => 4,
        "*" | "/" | "%" => 5,
        _ => return None,
    })
}

/// The operators by how tightly they bind, as the specification of the grammar lists them.
pub const PREC: &[(&str, u8)] = &[
    ("or", 1),
    ("and", 2),
    ("==", 3),
    ("!=", 3),
    ("<", 3),
    (">", 3),
    ("<=", 3),
    (">=", 3),
    ("+", 4),
    ("-", 4),
    ("*", 5),
    ("/", 5),
    ("%", 5),
];
