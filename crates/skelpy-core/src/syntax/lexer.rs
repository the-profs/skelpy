//! The words, numbers, texts, and symbols of a program, each at its place.

use super::ast::{Form, Literal};
use crate::errors::{CompileError, Result, Span};
use std::sync::Arc;

/// A token.
#[derive(Clone, Debug, PartialEq)]
pub struct Tok {
    /// Where it starts.
    pub span: Span,
    /// What it is.
    pub kind: TokKind,
    /// How a number is written, when it is not by its digits alone, `5_000` or `0xff`: what an edit of it looks for.
    pub written: Option<Box<str>>,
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
    /// Any other number.
    Literal(Literal),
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
    "match",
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
    "var",
    "while",
    "break",
    "continue",
    "return",
];

/// The words of a screen of nodes, which are names everywhere else.
pub const UI_WORDS: &[&str] = &["column", "row", "text", "button", "input", "scroll", "table", "cell", "layer", "form"];

/// The words of a program from `source`, from the place `at`, in `file` when it is not the program's own.
///
/// # Errors
///
/// A text that is not closed, an escape that is not one, a brace of a text that does not pair, or a number larger
/// than any kind of whole number holds.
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
            out.push(tok(start, TokKind::Str { s, parts, end: line }));
            continue;
        }
        if ch.is_ascii_digit() {
            let (kind, end) = number(&chars, i).map_err(|message| CompileError::new(start.clone(), message))?;
            let digits = chars[i..end].iter().all(char::is_ascii_digit);
            let written = (!digits).then(|| chars[i..end].iter().collect::<String>().into());
            for c in &chars[i..end] {
                bump(*c, &mut line, &mut col);
            }
            i = end;
            out.push(Tok { span: start, kind, written });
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
            out.push(tok(start, kind));
            continue;
        }
        let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        if matches!(two.as_str(), "<-" | "->" | "==" | "!=" | "<=" | ">=" | "<<" | "..") {
            bump(chars[i], &mut line, &mut col);
            bump(chars[i + 1], &mut line, &mut col);
            i += 2;
            out.push(tok(start, TokKind::Sym(two)));
            continue;
        }
        out.push(tok(start, TokKind::Sym(ch.to_string())));
        bump(ch, &mut line, &mut col);
        i += 1;
    }
    out.push(tok(span(line, col), TokKind::Eof));
    Ok(out)
}

// A token that is no number.
fn tok(span: Span, kind: TokKind) -> Tok {
    Tok { span, kind, written: None }
}

// The number at a place, and where it ends: digits, `0x` and hex digits, or `0b` and bits, with a `_` between two of
// them where the program likes one; and after decimal digits a point with digits after it, an exponent, or both. A point
// before a word is not the number's: `10.min`.
fn number(chars: &[char], from: usize) -> std::result::Result<(TokKind, usize), String> {
    let at = |i: usize| chars.get(i).copied().unwrap_or(' ');
    // The digits from a place, without what stands between them, and where they end.
    let digits = |mut i: usize, radix: u32| {
        let mut out = String::new();
        while at(i).is_digit(radix) || (at(i) == '_' && !out.is_empty() && at(i + 1).is_digit(radix)) {
            if at(i) != '_' {
                out.push(at(i));
            }
            i += 1;
        }
        (out, i)
    };
    let whole = |n: Option<u128>, written: &str| match n.map(|n| (n, i64::try_from(n))) {
        Some((_, Ok(n))) => Ok(TokKind::Num(n)),
        Some((n, Err(_))) => Ok(TokKind::Literal(Literal { text: n.to_string(), form: Form::Whole })),
        None => Err(format!("{written} is larger than any whole number holds, {}", u128::MAX)),
    };
    let radix = match (at(from), at(from + 1)) {
        ('0', 'x' | 'X') => 16,
        ('0', 'b' | 'B') => 2,
        _ => 10,
    };
    if radix != 10 {
        let (text, end) = digits(from + 2, radix);
        let last = (end..chars.len()).find(|i| !at(*i).is_ascii_alphanumeric() && at(*i) != '_').unwrap_or(chars.len());
        let written: String = chars[from..last].iter().collect();
        if text.is_empty() || last != end {
            let of = if radix == 16 { "0x is followed by hex digits, 0xff" } else { "0b is followed by bits, 0b101" };
            return Err(format!("{written} is not a number: {of}"));
        }
        return Ok((whole(u128::from_str_radix(&text, radix).ok(), &written)?, end));
    }
    let (mut text, mut end) = digits(from, 10);
    let mut form = Form::Whole;
    if at(end) == '.' && at(end + 1).is_ascii_digit() {
        let (part, after) = digits(end + 1, 10);
        text = format!("{text}.{part}");
        (form, end) = (Form::Point, after);
    }
    let sign = usize::from(matches!(at(end + 1), '+' | '-'));
    if matches!(at(end), 'e' | 'E') && at(end + 1 + sign).is_ascii_digit() {
        let (power, after) = digits(end + 1 + sign, 10);
        text = format!("{text}e{}{power}", if at(end + 1) == '-' { "-" } else { "" });
        (form, end) = (Form::Exponent, after);
    }
    if form == Form::Whole {
        return Ok((whole(text.parse().ok(), text.trim_start_matches('0'))?, end));
    }
    Ok((TokKind::Literal(Literal { text, form }), end))
}

/// The text of a file as the compiler and a package's hash read it: without a byte order mark, and with every line
/// ending a `\n`.
#[must_use]
pub fn read_source(text: &str) -> String {
    let bare = text.strip_prefix('\u{feff}').unwrap_or(text);
    if bare.contains('\r') { bare.replace("\r\n", "\n").replace('\r', "\n") } else { bare.to_string() }
}

/// Refuses a source with a character that turns the order what follows it is shown in, U+202A to U+202E and U+2066 to
/// U+2069: a person who reads the program would read another one than runs. A text in a language written from right to
/// left has none of them.
///
/// # Errors
///
/// The first of them, where it is.
pub fn check_order(source: &str, file: Option<&Arc<str>>) -> Result<()> {
    let turns = |c: char| matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    // Each is three bytes that start so, which a source in most languages has none of.
    let Some(at) = source.bytes().any(|b| b == 0xe2).then(|| source.find(turns)).flatten() else { return Ok(()) };
    let before = &source[..at];
    let count = |n: usize| u32::try_from(n + 1).unwrap_or(u32::MAX);
    let line = count(before.matches('\n').count());
    let col = count(before.rsplit('\n').next().unwrap_or_default().encode_utf16().count());
    let code = source[at..].chars().next().map_or(0, u32::from);
    let reason = format!("U+{code:04X} here changes the order the line is shown in, and not the one it is read in");
    Err(CompileError::new(Span::at(line, col, file), reason).help("take the character out: it is not seen"))
}

/// How tightly each operator binds: the parser reads by it, and `show` writes an expression back by it.
#[must_use]
pub fn prec(op: &str) -> Option<u8> {
    Some(match op {
        "or" => 1,
        "and" => 2,
        "==" | "!=" | "<" | ">" | "<=" | ">=" => 3,
        "|" => 4,
        "^" => 5,
        "&" => 6,
        "<<" | ">>" => 7,
        "+" | "-" => 8,
        "*" | "/" | "%" => 9,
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
    ("|", 4),
    ("^", 5),
    ("&", 6),
    ("<<", 7),
    (">>", 7),
    ("+", 8),
    ("-", 8),
    ("*", 9),
    ("/", 9),
    ("%", 9),
];

#[cfg(test)]
mod tests {
    use super::{TokKind, lex};
    use crate::syntax::ast::Form;

    // The tokens of a text, each number by its digits and its form.
    fn read(text: &str) -> Vec<String> {
        let toks = lex(text, None, None).expect("it reads");
        toks.iter()
            .filter_map(|tok| match &tok.kind {
                TokKind::Num(n) => Some(n.to_string()),
                TokKind::Literal(n) => Some(match n.form {
                    Form::Whole => format!("{} whole", n.text),
                    Form::Point => format!("{} point", n.text),
                    Form::Exponent => format!("{} exponent", n.text),
                }),
                TokKind::Id(word) | TokKind::Kw(word) | TokKind::Sym(word) => Some(word.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_number_is_read_to_its_end_and_no_further() {
        assert_eq!(read("1_000 0xFF 0b1010_1010 007"), ["1000", "255", "170", "7"]);
        assert_eq!(read("1.50 1e9 2.5E-3 1e+2"), ["1.50 point", "1e9 exponent", "2.5e-3 exponent", "1e2 exponent"]);
        // A point before a word is a unit's or a method's, and a letter that is no exponent is a word.
        assert_eq!(
            read("10.min 1.5.abs() 5 eur 2em 3e"),
            ["10", ".", "min", "1.5 point", ".", "abs", "(", ")", "5", "eur", "2", "em", "3", "e"]
        );
        assert_eq!(read("1_ 2__3 4_a"), ["1", "_", "2", "__3", "4", "_a"]);
        assert_eq!(
            read("9223372036854775807 9223372036854775808"),
            ["9223372036854775807", "9223372036854775808 whole"]
        );
        assert_eq!(read("a<-1 a<<1 a>>1"), ["a", "<-", "1", "a", "<<", "1", "a", ">", ">", "1"]);
    }

    #[test]
    fn what_is_no_number_is_said() {
        for (text, said) in [
            ("0x", "0x is not a number: 0x is followed by hex digits, 0xff"),
            ("0xfg", "0xfg is not a number: 0x is followed by hex digits, 0xff"),
            ("0b12", "0b12 is not a number: 0b is followed by bits, 0b101"),
            (
                "340282366920938463463374607431768211456",
                "340282366920938463463374607431768211456 is larger than any whole number holds, 340282366920938463463374607431768211455",
            ),
        ] {
            assert_eq!(lex(text, None, None).expect_err("no number").reason, said);
        }
    }
}
