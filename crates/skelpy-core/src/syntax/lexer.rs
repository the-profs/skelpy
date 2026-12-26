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
    /// How a number is written, when it is not by its digits alone, `5_000` or `0xff`: what an edit of it looks for; and
    /// what an `Eof` stands for that is not the end of all, the `}` of a hole.
    pub written: Option<Box<str>>,
}

impl Tok {
    // Whether a value ends with it.
    fn is_value(&self) -> bool {
        match &self.kind {
            TokKind::Id(_) | TokKind::Num(_) | TokKind::Literal(_) | TokKind::Str { .. } | TokKind::Pattern(_) => true,
            TokKind::Kw(word) => matches!(word.as_str(), "true" | "false" | "none"),
            TokKind::Sym(sign) => matches!(sign.as_str(), ")" | "]" | "}"),
            TokKind::Eof => false,
        }
    }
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
    /// A pattern, `r"\d+"`, as written between its quotes.
    Pattern(String),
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
    /// A hole.
    Hole {
        /// What it holds, as written.
        src: String,
        /// The same, read: its tokens, up to an `Eof` where it is closed.
        toks: Vec<Tok>,
    },
}

/// The words of the language everywhere: those that a value or a line of an effect starts with, or goes on from. None is
/// a name, but of a field, which is read after a dot. Every other word is one only where a form puts it.
pub const KEYWORDS: &[&str] = &[
    "if",
    "else",
    "match",
    "for",
    "in",
    "while",
    "break",
    "continue",
    "return",
    "let",
    "var",
    "as",
    "is",
    "not",
    "and",
    "or",
    "true",
    "false",
    "none",
    "some",
    "anyone",
    "history",
    "presence",
    "preview",
    "pending",
    "forgotten",
    "declassify",
    "allow",
    "reject",
    "drop",
    "forget",
    "after",
    "stop",
    "tell",
    "expect",
];

/// The words of a screen of nodes, which are names everywhere else.
pub const UI_WORDS: &[&str] = &["column", "row", "text", "button", "input", "scroll", "table", "cell", "layer", "form"];

/// How deep a text goes in the hole of another.
const HOLES: u32 = 50;

/// The words of a text that starts at the place `at`.
///
/// # Errors
///
/// A text that is not closed, an escape that is not one, a brace of a text that does not pair, or a number larger
/// than any kind of whole number holds.
pub fn lex(source: &str, at: &Span) -> Result<Vec<Tok>> {
    let chars: Vec<char> = source.chars().collect();
    Lexer::new(&chars, at, false).toks(false)
}

/// The words of a piece of a view, where a text is between single quotes too: the value of an attribute has the double
/// ones.
///
/// # Errors
///
/// As `lex`.
pub fn lex_view(source: &str, at: &Span) -> Result<Vec<Tok>> {
    let chars: Vec<char> = source.chars().collect();
    Lexer::new(&chars, at, true).toks(false)
}

/// Where a hole of the markup of a view is closed, one that opens at the first of these characters: how many are before
/// its `}`; none when nothing closes it.
///
/// # Errors
///
/// What is wrong in a text or a number inside it.
pub fn hole_end(markup: &[char], at: &Span) -> Result<Option<usize>> {
    let mut lexer = Lexer::new(markup, at, true);
    lexer.bump();
    match lexer.toks(true) {
        Ok(_) => Ok(Some(lexer.i)),
        Err(_) if lexer.ran_out || lexer.line > at.line => Ok(None),
        Err(err) => Err(err),
    }
}

struct Lexer<'a> {
    chars: &'a [char],
    i: usize,
    line: u32,
    // Counted in UTF-16 units, as JavaScript counts one.
    col: u32,
    at: &'a Span,
    // Whether a text may be between single quotes.
    single: bool,
    // In how many holes what is read is.
    holes: u32,
    // Whether a hole was left open: what is read ended in it, or what comes next cannot be in one.
    ran_out: bool,
}

impl<'a> Lexer<'a> {
    fn new(chars: &'a [char], at: &'a Span, single: bool) -> Lexer<'a> {
        Lexer { chars, i: 0, line: at.line, col: at.col, at, single, holes: 0, ran_out: false }
    }

    fn here(&self) -> Span {
        self.at.to(self.line, self.col)
    }

    fn see(&self, n: usize) -> Option<char> {
        self.chars.get(self.i + n).copied()
    }

    // Goes past one character.
    fn bump(&mut self) {
        let Some(ch) = self.see(0) else { return };
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += u32::try_from(ch.len_utf16()).unwrap_or(1);
        }
        self.i += 1;
    }

    fn past(&mut self, is: impl Fn(char) -> bool) -> String {
        let from = self.i;
        while self.see(0).is_some_and(&is) {
            self.bump();
        }
        self.chars[from..self.i].iter().collect()
    }

    fn opens_text(&self, n: usize) -> Option<char> {
        self.see(n).filter(|ch| *ch == '"' || (*ch == '\'' && self.single))
    }

    // The tokens up to the end, or, in a hole, to the `}` that closes it.
    fn toks(&mut self, in_hole: bool) -> Result<Vec<Tok>> {
        let mut out = Vec::new();
        let mut braces = 0;
        while let Some(ch) = self.see(0) {
            if matches!(ch, ' ' | '\t' | '\r' | '\n') {
                self.bump();
                continue;
            }
            let start = self.here();
            if ch == '/' && self.see(1) == Some('/') {
                if in_hole {
                    return Err(CompileError::new(start, "a hole of a text holds no comment")
                        .help("write it on the line before the text"));
                }
                self.past(|ch| ch != '\n');
                continue;
            }
            if in_hole && ch == '}' {
                if braces == 0 {
                    break;
                }
                braces -= 1;
            } else if ch == '{' {
                braces += 1;
            } else if in_hole && ch == '\\' && self.see(1) == Some('"') {
                return Err(CompileError::new(
                    start,
                    "a text in a hole is written as anywhere, with no \\ before its quotes",
                )
                .help("\"{names.join(\", \")}\""));
            }
            if let Some(quote) = self.opens_text(0) {
                // Nothing asks for a text after a value, `"{n" + 1`: this is the quote that was to close the text around.
                if in_hole && braces == 0 && out.last().is_some_and(Tok::is_value) {
                    self.ran_out = true;
                    return Err(not_closed(start));
                }
                let kind = self.text(quote).map_err(|err| {
                    let line = err.span.line;
                    if in_hole || line <= start.line {
                        return err;
                    }
                    CompileError::new(start.clone(), "unterminated string").help(format!(
                        "close it with {quote}, or, when it is of several lines, mend line {line}: {}",
                        err.reason
                    ))
                })?;
                out.push(tok(start, kind));
            } else if ch == 'r'
                && let Some(quote) = self.opens_text(1)
            {
                let kind = self.pattern(quote)?;
                out.push(tok(start, kind));
            } else if ch.is_ascii_digit() {
                let (kind, end) =
                    number(self.chars, self.i).map_err(|message| CompileError::new(start.clone(), message))?;
                let written = &self.chars[self.i..end];
                let digits = written.iter().all(char::is_ascii_digit);
                let written = (!digits).then(|| written.iter().collect::<String>().into());
                while self.i < end {
                    self.bump();
                }
                out.push(Tok { span: start, kind, written });
            } else if ch.is_ascii_alphabetic() || ch == '_' {
                let word = self.past(|ch| ch.is_ascii_alphanumeric() || ch == '_');
                let kind = if KEYWORDS.contains(&word.as_str()) { TokKind::Kw(word) } else { TokKind::Id(word) };
                out.push(tok(start, kind));
            } else {
                let two: String = self.chars[self.i..].iter().take(2).collect();
                let of_two = matches!(two.as_str(), "<-" | "->" | "==" | "!=" | "<=" | ">=" | "<<" | "..");
                self.bump();
                if of_two {
                    self.bump();
                }
                out.push(tok(start, TokKind::Sym(if of_two { two } else { ch.to_string() })));
            }
        }
        if in_hole && self.see(0).is_none() {
            self.ran_out = true;
            return Err(not_closed(self.here()));
        }
        out.push(Tok { span: self.here(), kind: TokKind::Eof, written: in_hole.then(|| "}".into()) });
        Ok(out)
    }

    // A text, from the quote that opens it to the one that closes it.
    fn text(&mut self, quote: char) -> Result<TokKind> {
        let start = self.here();
        self.bump();
        let (mut s, mut lit, mut parts) = (String::new(), String::new(), Vec::new());
        loop {
            let Some(ch) = self.see(0).filter(|ch| *ch != '\\' || self.see(1).is_some()) else {
                self.ran_out = true;
                return Err(CompileError::new(start, "unterminated string"));
            };
            if ch == quote {
                break;
            }
            let ch = match ch {
                '{' => {
                    let (src, toks) = self.hole()?;
                    if !lit.is_empty() {
                        parts.push(StrPart::Lit(std::mem::take(&mut lit)));
                    }
                    s.push('{');
                    s.push_str(&src);
                    s.push('}');
                    parts.push(StrPart::Hole { src, toks });
                    continue;
                }
                '}' => {
                    // In the hole of another text, it is more likely what that one was to end with.
                    self.ran_out |= self.holes > 0;
                    return Err(
                        CompileError::new(self.here(), "a } in a text closes nothing").help("write \\} for a brace")
                    );
                }
                '\\' => self.escape(quote)?,
                ch => ch,
            };
            s.push(ch);
            lit.push(ch);
            self.bump();
        }
        self.bump();
        if !lit.is_empty() {
            parts.push(StrPart::Lit(lit));
        }
        Ok(TokKind::Str { s, parts, end: self.line })
    }

    // A pattern, from the `r` before its quotes to the one that closes it, which no `\` is before. All of it is as it is
    // written, a `\` and a brace too.
    fn pattern(&mut self, quote: char) -> Result<TokKind> {
        let start = self.here();
        self.bump();
        self.bump();
        let mut written = String::new();
        loop {
            match self.see(0) {
                Some(ch) if ch == quote => break,
                Some('\\') if self.see(1).is_some_and(|ch| !matches!(ch, '\n' | '\r')) => {
                    written.push('\\');
                    self.bump();
                }
                Some(ch) if !matches!(ch, '\n' | '\r') => {}
                _ => {
                    self.ran_out = self.see(0).is_none();
                    return Err(CompileError::new(start, "a pattern is closed on its line")
                        .help(format!("r{quote}\\d+{quote}; the end of a line in what it finds is \\n")));
                }
            }
            written.extend(self.see(0));
            self.bump();
        }
        self.bump();
        Ok(TokKind::Pattern(written))
    }

    // What an escape stands for, with its last character still to go past.
    fn escape(&mut self, quote: char) -> Result<char> {
        let start = self.here();
        self.bump();
        match self.see(0) {
            Some('n') => Ok('\n'),
            Some('t') => Ok('\t'),
            Some('r') => Ok('\r'),
            Some('u') if self.see(1) == Some('{') => self.by_number(&start),
            Some(ch) if matches!(ch, '\\' | '"' | '{' | '}') || ch == quote => Ok(ch),
            other => {
                let shown = other.unwrap_or_default();
                let known = "a text knows \\n, \\t, \\r, \\u{e9}, \\\\, \\\", \\{, and \\}";
                Err(CompileError::new(start, format!("\\{shown} is not an escape: {known}")))
            }
        }
    }

    // The character of a number of Unicode, `\u{e9}`, from its `u` to its `}`, which is still to go past.
    fn by_number(&mut self, start: &Span) -> Result<char> {
        self.bump();
        self.bump();
        let mut number = String::new();
        while let Some(digit) = self.see(0).filter(char::is_ascii_hexdigit) {
            number.push(digit);
            self.bump();
        }
        let found = (self.see(0) == Some('}') && number.len() <= 6)
            .then(|| u32::from_str_radix(&number, 16).ok().and_then(char::from_u32));
        found.flatten().ok_or_else(|| {
            CompileError::new(start.clone(), format!("\\u{{{number}}} is not a character"))
                .help("the number of one of Unicode, of one to six digits of base 16: \\u{e9} is é")
        })
    }

    // A hole of a text, from its `{` to its `}`: what it holds, as written and as tokens. The texts in it are texts as
    // any other, with holes of their own.
    fn hole(&mut self) -> Result<(String, Vec<Tok>)> {
        let open = self.here();
        if self.holes == HOLES {
            return Err(CompileError::new(open, format!("a text is in the hole of another {HOLES} deep at most"))
                .help("name the text inside with let"));
        }
        self.bump();
        let from = self.i;
        self.holes += 1;
        let read = self.toks(true);
        self.holes -= 1;
        // Past a `}` that was forgotten the quotes turn over: what is code is read as text, and the other way round. So a
        // mistake found on a line after this one is most likely of this hole.
        let toks =
            read.map_err(|err| if self.ran_out || self.line > open.line { not_closed(open.clone()) } else { err })?;
        if toks.len() == 1 && self.line > open.line {
            return Err(not_closed(open));
        } else if toks.len() == 1 {
            return Err(CompileError::new(open, "an empty hole").help("say what it shows, or write \\{\\} for braces"));
        }
        let src = self.chars[from..self.i].iter().collect();
        self.bump();
        Ok((src, toks))
    }
}

fn not_closed(hole: Span) -> CompileError {
    CompileError::new(hole, "a { in a text is not closed").help("close it with }, or write \\{ for a brace")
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
    use super::{HOLES, Span, StrPart, Tok, TokKind, hole_end, lex, lex_view};
    use crate::syntax::ast::Form;

    // The tokens of a text, each number by its digits and its form.
    fn read(text: &str) -> Vec<String> {
        let toks = lex(text, &Span::at(1, 1, None)).expect("it reads");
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
            assert_eq!(lex(text, &Span::at(1, 1, None)).expect_err("no number").reason, said);
        }
    }

    // The words of a text, one after another: a text by its parts, a hole as `{…}` of the words in it.
    fn words(toks: &[Tok]) -> String {
        let word = |tok: &Tok| match &tok.kind {
            TokKind::Id(word) | TokKind::Kw(word) | TokKind::Sym(word) => word.clone(),
            TokKind::Num(n) => n.to_string(),
            TokKind::Pattern(pattern) => format!("r<{pattern}>"),
            TokKind::Str { parts, .. } => {
                let part = |part: &StrPart| match part {
                    StrPart::Lit(text) => text.clone(),
                    StrPart::Hole { toks, .. } => format!("{{{}}}", words(toks)),
                };
                format!("<{}>", parts.iter().map(part).collect::<String>())
            }
            _ => String::new(),
        };
        toks.iter().map(word).collect::<Vec<_>>().join(" ").trim_end().to_owned()
    }

    fn mistake(text: &str) -> String {
        let err = lex(text, &Span::at(1, 1, None)).expect_err("a mistake");
        format!("{}:{} {}", err.span.line, err.span.col, err.reason)
    }

    #[test]
    fn a_text_in_a_hole_is_a_text_as_any_other() {
        for (text, read) in [
            (r#""a {b} c""#, "<a {b} c>"),
            (r#""{names.join(", ")}.""#, "<{names . join ( <, > )}.>"),
            (r#""{f("{g("}")}")}""#, "ERR"),
            (r#""{f("{g("\}")}")}""#, "<{f ( <{g ( <}> )}> )}>"),
            (r#""{Point { x: 1 }}" b"#, "<{Point { x : 1 }}> b"),
            (r#""{t.find(r"[{"]}\"")}""#, "ERR"),
            (r#""{t.find(r"\"}")}" b"#, r#"<{t . find ( r<\"}> )}> b"#),
            ("\"a\n{b}\" c", "<a\n{b}> c"),
            (r#"r"\d{2}" rs r "a""#, r"r<\d{2}> rs r <a>"),
        ] {
            let got = lex(text, &Span::at(1, 1, None)).map_or_else(|_| "ERR".to_owned(), |toks| words(&toks));
            assert_eq!(got, read, "{text}");
        }
        // Between single quotes too in a view, where an attribute has the double ones.
        let view = lex_view(r"names.join(', ') + '\'' + r'\d'", &Span::at(1, 1, None)).expect("it reads");
        assert_eq!(words(&view), "names . join ( <, > ) + <'> + r<\\d>");
        let markup: Vec<char> = r"{f('\}')} and {".chars().collect();
        assert_eq!(hole_end(&markup, &Span::at(1, 1, None)), Ok(Some(8)));
        assert_eq!(hole_end(&markup[..5], &Span::at(1, 1, None)), Ok(None));
    }

    #[test]
    fn an_escape_is_the_character_it_stands_for() {
        let text = r#""\n\t\r\\\"\{\}\u{e9}\u{1F600}\u{0}""#;
        let toks = lex(text, &Span::at(1, 1, None)).expect("it reads");
        assert_eq!(words(&toks), "<\n\t\r\\\"{}\u{e9}\u{1F600}\0>");
    }

    #[test]
    fn what_is_wrong_in_a_text_is_said_where_it_is() {
        let deep = |n: u32| (0..n).fold("a".to_owned(), |inner, _| format!("\"{{{inner}}}\""));
        lex(&deep(HOLES), &Span::at(1, 1, None)).expect("as deep as it goes");
        let too_deep = mistake(&deep(HOLES + 1));
        assert!(too_deep.ends_with("a text is in the hole of another 50 deep at most"), "{too_deep}");
        for (text, said) in [
            ("x \"abc", "1:3 unterminated string"),
            ("x \"abc\\", "1:3 unterminated string"),
            ("\"a}\"", "1:3 a } in a text closes nothing"),
            ("\"a {}\"", "1:4 an empty hole"),
            ("\"a { }\"", "1:4 an empty hole"),
            ("\"a {b\"", "1:4 a { in a text is not closed"),
            ("\"a {b\"\nc \"d\"\n", "1:4 a { in a text is not closed"),
            ("\"{f(\"{b\")}\"", "1:2 a { in a text is not closed"),
            ("\"a {0x} b\"", "1:5 0x is not a number: 0x is followed by hex digits, 0xff"),
            ("\"\\u{d800}\"", "1:2 \\u{d800} is not a character"),
            ("\"\\u{}\"", "1:2 \\u{} is not a character"),
            ("\"\\u{0000041}\"", "1:2 \\u{0000041} is not a character"),
            ("r\"\\d\n\"", "1:1 a pattern is closed on its line"),
            ("r\"\\d\\", "1:1 a pattern is closed on its line"),
        ] {
            assert_eq!(mistake(text), said, "{text}");
        }
        assert!(mistake("\"\\q\"").starts_with("1:2 \\q is not an escape: a text knows "));
    }
}
