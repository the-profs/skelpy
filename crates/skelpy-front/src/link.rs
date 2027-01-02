//! What a page downloads of what its screens are drawn with: one module that holds only what the screens of a
//! program reach, written without its comments and without the spaces a reader needs (docs/design/compiled.md, "What
//! a page downloads").
//!
//! It reads JavaScript as its words, and no further. That is enough because the sources it links are this crate's
//! own (`js/`), written to a form a test holds them to: each thing a module says at its top is one declaration that
//! starts its line, `const`, `let`, `function`, or `class`, with one name; a module imports a name as it is; and a
//! name one module says at its top means nothing else in another.
//!
//! What is joined is written with a short name in place of each name of its own (`standing`, `shorter`). A word is a
//! name or the name of a field by where it stands, and each word that is a name and neither the language's nor the
//! browser's is given one short name wherever it is said in the module: two names stay two and one stays one, so
//! what a name means where it is read is what it meant. A field keeps its name, since a value goes where the module
//! does not see it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A name, a keyword, or a number.
    Word,
    Punct,
    /// A text between quotes, or a piece of a template: its start to the first `${`, from a `}` to the next, or its
    /// end.
    Text,
    Regex,
    /// Where a line ends, between two words of the source.
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Token<'s> {
    kind: Kind,
    text: &'s str,
    /// Whether it is the first of its line, with nothing before it.
    first: bool,
}

const PUNCTS: &[&str] = &[
    ">>>=", "...", "===", "!==", "**=", "<<=", ">>=", ">>>", "&&=", "||=", "??=", "=>", "==", "!=", "<=", ">=", "&&",
    "||", "??", "?.", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<", ">>", "**",
];

/// The keywords a value comes after, so a `/` after one starts a pattern and divides nothing.
const BEFORE_A_VALUE: &[&str] = &[
    "return",
    "typeof",
    "instanceof",
    "in",
    "of",
    "new",
    "delete",
    "void",
    "throw",
    "case",
    "do",
    "else",
    "yield",
    "await",
];

/// The words JavaScript keeps for itself, and those it reads as its own where they stand: none is given another
/// name.
const KEPT: &[&str] = &[
    "arguments",
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "get",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "of",
    "return",
    "set",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "yield",
];

/// What a browser names that the sources read by its name. A name of the browser's that is not here would be given
/// a short one, which nothing holds: a test says each name that is given one and that no module binds.
const BROWSERS: &[&str] = &[
    "Array",
    "BigInt",
    "Blob",
    "DataView",
    "Element",
    "Error",
    "FinalizationRegistry",
    "HTMLTitleElement",
    "Infinity",
    "Map",
    "Math",
    "Number",
    "Object",
    "Promise",
    "RegExp",
    "Response",
    "Set",
    "String",
    "Symbol",
    "TextDecoder",
    "TextEncoder",
    "URL",
    "Uint8Array",
    "WeakMap",
    "WebAssembly",
    "WebSocket",
    "addEventListener",
    "atob",
    "btoa",
    "clearTimeout",
    "console",
    "crypto",
    "decodeURIComponent",
    "document",
    "fetch",
    "history",
    "location",
    "navigator",
    "parseInt",
    "queueMicrotask",
    "sessionStorage",
    "setTimeout",
    "undefined",
    "window",
];

// Whether a word that stands as a name is one of the module's own, which may be given another.
fn own(word: &str) -> bool {
    !KEPT.contains(&word) && !BROWSERS.contains(&word)
}

fn word_part(letter: char) -> bool {
    letter.is_ascii_alphanumeric() || letter == '_' || letter == '$' || !letter.is_ascii()
}

struct Reader<'s> {
    source: &'s str,
    at: usize,
    out: Vec<Token<'s>>,
    /// Where the line being read starts.
    line: usize,
}

impl<'s> Reader<'s> {
    fn rest(&self) -> &'s str {
        &self.source[self.at..]
    }

    fn push(&mut self, kind: Kind, from: usize) {
        let first = from == self.line;
        self.out.push(Token { kind, text: &self.source[from..self.at], first });
    }

    fn ended(&mut self) {
        if self.out.last().is_some_and(|last| last.kind != Kind::Line) {
            self.out.push(Token { kind: Kind::Line, text: "\n", first: false });
        }
        self.line = self.at;
    }

    // A text between two of one quote.
    fn quoted(&mut self, quote: char) {
        let from = self.at;
        let mut letters = self.rest().char_indices().skip(1);
        while let Some((at, letter)) = letters.next() {
            if letter == '\\' {
                letters.next();
            } else if letter == quote {
                self.at = from + at + 1;
                self.push(Kind::Text, from);
                return;
            }
        }
        self.at = self.source.len();
        self.push(Kind::Text, from);
    }

    // A piece of a template, from where it is to the `${` or the end of the template that comes first: whether the
    // template goes on.
    fn piece(&mut self) -> bool {
        let from = self.at;
        let mut letters = self.rest().char_indices().skip(1).peekable();
        while let Some((at, letter)) = letters.next() {
            match letter {
                '\\' => {
                    letters.next();
                }
                '`' => {
                    self.at = from + at + 1;
                    self.push(Kind::Text, from);
                    return false;
                }
                '$' if letters.peek().is_some_and(|(_, next)| *next == '{') => {
                    self.at = from + at + 2;
                    self.push(Kind::Text, from);
                    return true;
                }
                _ => {}
            }
        }
        self.at = self.source.len();
        self.push(Kind::Text, from);
        false
    }

    fn pattern(&mut self) {
        let from = self.at;
        let mut class = false;
        let mut letters = self.rest().char_indices().skip(1);
        let mut end = self.source.len() - from;
        while let Some((at, letter)) = letters.next() {
            match letter {
                '\\' => {
                    letters.next();
                }
                '[' => class = true,
                ']' => class = false,
                '/' if !class => {
                    end = at + 1;
                    break;
                }
                _ => {}
            }
        }
        self.at = from + end;
        self.at += self.rest().find(|letter: char| !word_part(letter)).unwrap_or(self.rest().len());
        self.push(Kind::Regex, from);
    }

    // Whether a `/` here starts a pattern: after nothing, after a sign that a value follows, or after a keyword
    // that one follows.
    fn value_next(&self) -> bool {
        match self.out.iter().rev().find(|token| token.kind != Kind::Line) {
            None => true,
            Some(Token { kind: Kind::Punct, text, .. }) => !matches!(*text, ")" | "]" | "}"),
            Some(Token { kind: Kind::Word, text, .. }) => BEFORE_A_VALUE.contains(text),
            Some(_) => false,
        }
    }

    // The words up to the `}` that closes what was open when this was asked, or to the end.
    fn words(&mut self) {
        let mut open = 0usize;
        while let Some(letter) = self.rest().chars().next() {
            let from = self.at;
            match letter {
                '\n' => {
                    self.at += 1;
                    self.ended();
                }
                _ if letter.is_whitespace() => {
                    self.at += letter.len_utf8();
                    if from == self.line {
                        // A line that starts with a space starts nothing at the top of a module.
                        self.line = usize::MAX;
                    }
                }
                '/' if self.rest().starts_with("//") => {
                    self.at += self.rest().find('\n').unwrap_or(self.rest().len());
                    if from == self.line {
                        self.line = self.at;
                    }
                }
                '/' if self.rest().starts_with("/*") => {
                    let said = self.rest().find("*/").map_or(self.rest().len(), |end| end + 2);
                    let lines = self.rest()[..said].contains('\n');
                    self.at += said;
                    if lines {
                        self.ended();
                    }
                }
                '\'' | '"' => self.quoted(letter),
                '`' => {
                    while self.piece() {
                        self.words();
                    }
                }
                '/' if self.value_next() => self.pattern(),
                '}' if open == 0 => return,
                _ if word_part(letter) => {
                    // A number holds its point, and a name does not.
                    let number = letter.is_ascii_digit();
                    let more = |letter: char| !(word_part(letter) || number && letter == '.');
                    self.at += self.rest().find(more).unwrap_or(self.rest().len());
                    self.push(Kind::Word, from);
                }
                _ => {
                    let sign = PUNCTS.iter().find(|sign| self.rest().starts_with(**sign));
                    self.at += sign.map_or(letter.len_utf8(), |sign| sign.len());
                    match letter {
                        '{' | '(' | '[' => open += 1,
                        '}' | ')' | ']' => open = open.saturating_sub(1),
                        _ => {}
                    }
                    self.push(Kind::Punct, from);
                }
            }
        }
    }
}

fn read(source: &str) -> Vec<Token<'_>> {
    let mut reader = Reader { source, at: 0, out: Vec::new(), line: 0 };
    loop {
        reader.words();
        if reader.at >= source.len() {
            return reader.out;
        }
        // A `}` that closes nothing: it is written as it is.
        reader.at += 1;
        reader.push(Kind::Punct, reader.at - 1);
    }
}

// Whether a statement may end with this, so that the end of its line may be the end of it.
fn ends(token: &Token) -> bool {
    match token.kind {
        Kind::Word | Kind::Text | Kind::Regex => true,
        Kind::Punct => matches!(token.text, ")" | "]" | "}" | "++" | "--"),
        Kind::Line => false,
    }
}

// Whether a statement may start with this, or the line before it go on into it wrongly.
fn begins(token: &Token) -> bool {
    match token.kind {
        Kind::Word | Kind::Text | Kind::Regex => true,
        Kind::Punct => matches!(token.text, "(" | "[" | "{" | "+" | "-" | "++" | "--" | "!" | "~" | "/"),
        Kind::Line => false,
    }
}

// Whether two that follow each other are read as they are only with a space between.
fn apart(before: &Token, after: &Token) -> bool {
    let (a, b) = (before.text, after.text);
    match (before.kind, after.kind) {
        (Kind::Word | Kind::Regex, Kind::Word) => true,
        (Kind::Word, Kind::Punct) => b.starts_with('.') && a.bytes().all(|byte| byte.is_ascii_digit()),
        (Kind::Punct, Kind::Punct) => {
            (a.ends_with('+') && b.starts_with('+'))
                || (a.ends_with('-') && b.starts_with('-'))
                || (a.ends_with('/') && b.starts_with('/'))
        }
        (Kind::Punct, Kind::Regex) => a.ends_with('/'),
        _ => false,
    }
}

// The words written as a browser reads them and no reader needs them: a line ends only where a statement may, a
// space stands only where two words would be one, and the comma after the last of a list is not said.
fn written(tokens: &[Token], out: &mut String) {
    let sign = |token: Option<&Token>, signs: &[&str]| {
        token.is_some_and(|token| token.kind == Kind::Punct && signs.contains(&token.text))
    };
    let words: Vec<&Token> = tokens.iter().filter(|token| token.kind != Kind::Line).collect();
    let mut before: Option<&Token> = None;
    let mut line = false;
    let mut at = 0;
    for token in tokens {
        if token.kind == Kind::Line {
            line = true;
            continue;
        }
        at += 1;
        let last = sign(Some(token), &[","]) && sign(words.get(at).copied(), &[")", "]", "}"]);
        if last && !sign(before, &[",", "[", "("]) {
            continue;
        }
        if let Some(before) = before {
            if line && ends(before) && begins(token) {
                out.push('\n');
            } else if apart(before, token) {
                out.push(' ');
            }
        }
        out.push_str(token.text);
        before = Some(token);
        line = false;
    }
}

/// JavaScript without its comments and the spaces a reader needs, and the same to a browser.
pub(crate) fn compact(source: &str) -> String {
    let mut out = String::with_capacity(source.len());
    let tokens = read(source);
    written(&renamed(&tokens, &standing(&tokens), &BTreeMap::new()), &mut out);
    out.push('\n');
    out
}

/// What a module says at its top.
#[derive(Debug, PartialEq, Eq)]
enum Said<'s> {
    /// What it takes from another module: the names.
    Import(Vec<&'s str>),
    /// One thing it names, and whether it gives it to who imports the module.
    Named { name: &'s str, given: bool },
    /// Anything else, which is done when the module is read.
    Done,
}

struct Item<'s> {
    said: Said<'s>,
    /// Its words, without the `export` before them.
    tokens: Vec<Token<'s>>,
}

/// What stops a computation (`js/values.js`), which is given first why it does.
const STOPS: &str = "bail";

// The words of a module without why each of its computations stops: a page is on its guard for a stop and says nothing
// of it, and who reads why, the checks, runs the sources.
fn unsaid(tokens: Vec<Token<'_>>) -> Vec<Token<'_>> {
    let mut out: Vec<Token> = Vec::with_capacity(tokens.len());
    let mut tokens = tokens.into_iter();
    while let Some(mut token) = tokens.next() {
        if token.kind == Kind::Text && matches!(out[..], [.., Token { text: STOPS, .. }, Token { text: "(", .. }]) {
            // A template is its pieces and what is between them.
            let mut open = usize::from(is_open(&token));
            while open > 0
                && let Some(piece) = tokens.next()
            {
                if piece.kind == Kind::Text {
                    open = open + usize::from(is_open(&piece)) - usize::from(piece.text.starts_with('}'));
                }
            }
            token = Token { kind: Kind::Word, text: "0", first: false };
        }
        out.push(token);
    }
    out
}

// A module as the things it says at its top, each from a word that starts a line outside every bracket to the next.
fn items(source: &str) -> Vec<Item<'_>> {
    let tokens = unsaid(read(source));
    let mut out: Vec<Vec<Token>> = Vec::new();
    let mut open = 0usize;
    for token in tokens {
        if token.kind == Kind::Punct {
            match token.text {
                "{" | "(" | "[" => open += 1,
                "}" | ")" | "]" => open = open.saturating_sub(1),
                _ => {}
            }
        }
        // A piece of a template that ends with `${` opens what the piece after it closes.
        if token.kind == Kind::Text {
            if token.text.ends_with("${") {
                open += 1;
            }
            if token.text.starts_with('}') {
                open = open.saturating_sub(1);
            }
        }
        let closes = token.kind == Kind::Punct && matches!(token.text, "}" | ")" | "]");
        if token.first && token.kind != Kind::Line && !closes && open <= usize::from(is_open(&token)) {
            out.push(Vec::new());
        }
        if let Some(item) = out.last_mut() {
            item.push(token);
        }
    }
    out.into_iter().map(item).collect()
}

fn is_open(token: &Token) -> bool {
    (token.kind == Kind::Punct && matches!(token.text, "{" | "(" | "["))
        || (token.kind == Kind::Text && token.text.ends_with("${"))
}

fn item(mut tokens: Vec<Token<'_>>) -> Item<'_> {
    while tokens.last().is_some_and(|last| last.kind == Kind::Line) {
        tokens.pop();
    }
    let words: Vec<&str> = tokens.iter().filter(|token| token.kind != Kind::Line).map(|token| token.text).collect();
    if words.first() == Some(&"import") {
        let names = words.iter().skip(1).take_while(|word| **word != "from");
        let names = names.filter(|word| !matches!(**word, "{" | "}" | ",")).copied().collect();
        return Item { said: Said::Import(names), tokens };
    }
    let given = words.first() == Some(&"export");
    let after = usize::from(given);
    let named = matches!(words.get(after), Some(&("const" | "let" | "function" | "class")));
    let name = words.get(after + 1).copied().filter(|name| named && name.chars().all(word_part));
    match name {
        Some(name) => {
            if given {
                tokens.remove(0);
            }
            Item { said: Said::Named { name, given }, tokens }
        }
        None => Item { said: Said::Done, tokens },
    }
}

// The names an item reads: each word of it that stands as a name (`standing`).
fn read_by<'a, 's>(item: &'a Item<'s>, stood: &'a [Option<Stands>]) -> impl Iterator<Item = &'s str> + 'a {
    let names = item.tokens.iter().zip(stood).filter(|(_, stands)| matches!(stands, Some(Stands::Name | Stands::Both)));
    names.map(|(token, _)| token.text)
}

/// What is open around a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Open {
    /// Statements, between braces.
    Block,
    /// The fields of a value, or of what takes a value apart, between braces: whether a field starts at the next
    /// word.
    Fields(bool),
    /// The body of a class, which names what it holds.
    Class,
    /// Round or square brackets, or a value in a template.
    Other,
}

/// What a word is where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stands {
    /// A name: the module's own, the browser's, or a word of the language.
    Name,
    /// The name of a field, which a value has wherever it goes.
    Field,
    /// A field said by the name that holds its value, `{ a }`: both.
    Both,
}

// What each word of an item is where it stands, and nothing for a number and for what is no word: by what is open
// around it, and by what is before and after it. A brace opens statements where JavaScript reads a statement: after
// `)`, `=>`, `else`, `try`, `catch`, `finally`, `do`, and the colon of a `case`, and where a statement starts. After
// `class` it opens the body of the class, and anywhere else the fields of a value.
fn standing(tokens: &[Token]) -> Vec<Option<Stands>> {
    let words: Vec<usize> = (0..tokens.len()).filter(|at| tokens[*at].kind != Kind::Line).collect();
    let sign = |token: Option<&Token>, signs: &[&str]| {
        token.is_some_and(|token| token.kind == Kind::Punct && signs.contains(&token.text))
    };
    let mut out = vec![None; tokens.len()];
    let mut open: Vec<Open> = Vec::new();
    // A `class` whose body is not open yet; a `case` whose colon has not come, by how much was open at it; and
    // whether that colon is what came last.
    let mut class = false;
    let mut case: Option<usize> = None;
    let mut labelled = false;
    for (nth, at) in words.iter().enumerate() {
        let token = &tokens[*at];
        let before = nth.checked_sub(1).map(|nth| &tokens[words[nth]]);
        let after = words.get(nth + 1).map(|at| &tokens[*at]);
        let after_label = std::mem::take(&mut labelled);
        // What comes is not the start of a field, but after a comma, or when a word says so below.
        let starts = matches!(open.last(), Some(Open::Fields(true)));
        if let Some(Open::Fields(starts)) = open.last_mut() {
            *starts = false;
        }
        match token.kind {
            Kind::Line | Kind::Regex => {}
            Kind::Text => {
                // A piece of a template closes the value before it and opens the one after it.
                if token.text.starts_with('}') {
                    open.pop();
                }
                if token.text.ends_with("${") {
                    open.push(Open::Other);
                }
            }
            Kind::Punct => match token.text {
                "{" => {
                    let block = match before {
                        None => true,
                        Some(before) => match before.kind {
                            Kind::Punct => {
                                matches!(before.text, ")" | "=>" | "{" | "}" | ";")
                                    || (before.text == ":" && after_label)
                            }
                            Kind::Word => matches!(before.text, "else" | "try" | "catch" | "finally" | "do"),
                            Kind::Text => !before.text.ends_with("${"),
                            Kind::Regex | Kind::Line => true,
                        },
                    };
                    open.push(if std::mem::take(&mut class) {
                        Open::Class
                    } else if block {
                        Open::Block
                    } else {
                        Open::Fields(true)
                    });
                }
                "(" | "[" => open.push(Open::Other),
                ")" | "]" | "}" => {
                    open.pop();
                }
                "," => {
                    if let Some(Open::Fields(starts)) = open.last_mut() {
                        *starts = true;
                    }
                }
                ":" if case == Some(open.len()) => {
                    case = None;
                    labelled = true;
                }
                _ => {}
            },
            Kind::Word if token.text.starts_with(|letter: char| letter.is_ascii_digit()) => {}
            Kind::Word => {
                let stands = if sign(before, &[".", "?."]) || open.last() == Some(&Open::Class) {
                    Stands::Field
                } else if starts {
                    // A word before the name of a field, as `get` or `async`: the field starts after it.
                    let said_of_it = after.is_some_and(|after| after.kind == Kind::Word);
                    if let Some(Open::Fields(starts)) = open.last_mut() {
                        *starts = said_of_it;
                    }
                    if said_of_it || sign(after, &[":", "("]) {
                        Stands::Field
                    } else if sign(after, &[",", "}", "="]) {
                        Stands::Both
                    } else {
                        Stands::Name
                    }
                } else {
                    Stands::Name
                };
                if stands == Stands::Name {
                    match token.text {
                        "class" => class = true,
                        "case" => case = Some(open.len()),
                        "default" if sign(after, &[":"]) => case = Some(open.len()),
                        _ => {}
                    }
                }
                out[*at] = Some(stands);
            }
        }
    }
    out
}

// Short names in the order they are given: of one letter, then of two, then of three, none of them a word that is
// kept.
fn short_names() -> impl Iterator<Item = String> {
    const FIRST: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const NEXT: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let one = FIRST.chars().map(String::from);
    let two = FIRST.chars().flat_map(|a| NEXT.chars().map(move |b| format!("{a}{b}")));
    let three =
        FIRST.chars().flat_map(|a| NEXT.chars().flat_map(move |b| NEXT.chars().map(move |c| format!("{a}{b}{c}"))));
    one.chain(two).chain(three).filter(|name| own(name))
}

// The short name of each name of the items' own: the more a name is said, the shorter the one it is given, and of
// two said as often the first by its letters comes first, so the same sources are always written the same.
fn shorter<'s>(items: &[(&Item<'s>, &[Option<Stands>])]) -> BTreeMap<&'s str, String> {
    let mut said: BTreeMap<&str, usize> = BTreeMap::new();
    for (item, stood) in items {
        for name in read_by(item, stood).filter(|name| own(name)) {
            *said.entry(name).or_default() += 1;
        }
    }
    let mut by_count: Vec<(&str, usize)> = said.into_iter().collect();
    by_count.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    by_count.into_iter().map(|(name, _)| name).zip(short_names()).collect()
}

// The words of an item with each name of its own as its short one; a field said by the name that holds its value is
// said with both, the field as it is and the short name after it. And what a browser reads the same in fewer letters
// is written so: `let` for `const`, which are one to code that assigns such a name once; `!0`, `!1`, and `void 0` for
// `true`, `false`, and `undefined` where they are values and neither a field nor a power is asked of them; and the
// one name an arrow function takes without its brackets.
fn renamed<'a>(tokens: &[Token<'a>], stood: &[Option<Stands>], names: &'a BTreeMap<&str, String>) -> Vec<Token<'a>> {
    let sign =
        |at: usize, text: &str| tokens.get(at).is_some_and(|token| token.kind == Kind::Punct && token.text == text);
    let name = |at: usize| stood.get(at) == Some(&Some(Stands::Name));
    // Where the brackets of an arrow function open around one name.
    let alone = |at: usize| sign(at, "(") && name(at + 1) && sign(at + 2, ")") && sign(at + 3, "=>");
    let mut out = Vec::with_capacity(tokens.len());
    for (at, (token, stands)) in tokens.iter().zip(stood).enumerate() {
        if alone(at) || at.checked_sub(2).is_some_and(alone) {
            continue;
        }
        if name(at) {
            // What is asked of such a word, a field or a power, is asked of the word itself.
            let after = tokens[at + 1..].iter().find(|token| token.kind != Kind::Line);
            let asked =
                after.is_some_and(|after| after.kind == Kind::Punct && matches!(after.text, "." | "?." | "[" | "**"));
            let brief: &[(Kind, &str)] = match token.text {
                "const" => &[(Kind::Word, "let")],
                "true" if !asked => &[(Kind::Punct, "!"), (Kind::Word, "0")],
                "false" if !asked => &[(Kind::Punct, "!"), (Kind::Word, "1")],
                "undefined" if !asked => &[(Kind::Word, "void"), (Kind::Word, "0")],
                _ => &[],
            };
            if !brief.is_empty() {
                out.extend(brief.iter().map(|(kind, text)| Token { kind: *kind, text, first: false }));
                continue;
            }
        }
        let short = match stands {
            Some(Stands::Name | Stands::Both) => names.get(token.text),
            _ => None,
        };
        match (stands, short) {
            (Some(Stands::Both), Some(short)) => {
                out.push(*token);
                out.push(Token { kind: Kind::Punct, text: ":", first: false });
                out.push(Token { kind: Kind::Word, text: short, first: false });
            }
            (_, Some(short)) => out.push(Token { text: short, ..*token }),
            _ => out.push(*token),
        }
    }
    out
}

/// What a joined module gives to who imports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gives {
    /// Each thing it holds that a module gave: who imports it is not known, as of a module a page written by hand
    /// takes.
    Held,
    /// What was wanted and no more: each module that imports it is known, and said what it takes.
    Wanted,
}

/// A module that was joined, as the page of a module joined after it holds it: what that one reaches of what it gives
/// is taken from it, by its address, and is not held twice.
#[derive(Clone, Copy)]
pub(crate) struct Beside<'a> {
    pub(crate) address: &'a str,
    pub(crate) module: &'a Linked,
}

/// Modules joined to one: what it says, and the names of what it gives.
#[derive(Clone, Debug, Default)]
pub(crate) struct Linked {
    pub(crate) text: String,
    pub(crate) gives: BTreeSet<String>,
}

/// The modules joined to one that holds what `wanted` names and what that reaches, in the order the modules are
/// given in, which is the order a browser reads them in when each imports the ones before it. What it gives, it gives
/// by the name the module that gave it said, and what it reaches of what one beside it gives it takes from that one.
pub(crate) fn link(modules: &[&str], wanted: &BTreeSet<&str>, gives: Gives, beside: Option<Beside>) -> Linked {
    let all: Vec<Item> = modules.iter().flat_map(|module| items(module)).collect();
    let named: BTreeMap<&str, usize> = all
        .iter()
        .enumerate()
        .filter_map(|(at, item)| match item.said {
            Said::Named { name, .. } => Some((name, at)),
            _ => None,
        })
        .collect();
    let stood: Vec<Vec<Option<Stands>>> = all.iter().map(|item| standing(&item.tokens)).collect();
    // What is done as a module is read is kept, and what it reads with it.
    let mut kept = vec![false; all.len()];
    let mut reach: Vec<usize> = wanted.iter().filter_map(|name| named.get(name).copied()).collect();
    reach.extend(all.iter().enumerate().filter(|(_, item)| item.said == Said::Done).map(|(at, _)| at));
    let mut taken: BTreeSet<&str> = BTreeSet::new();
    while let Some(at) = reach.pop() {
        if std::mem::replace(&mut kept[at], true) {
            continue;
        }
        for name in read_by(&all[at], &stood[at]) {
            let Some(read) = named.get(name) else { continue };
            if beside.is_some_and(|beside| beside.module.gives.contains(name)) {
                taken.insert(name);
            } else if !kept[*read] {
                reach.push(*read);
            }
        }
    }
    let held: Vec<(&Item, &[Option<Stands>])> = all
        .iter()
        .zip(&stood)
        .zip(&kept)
        .filter(|((item, _), kept)| **kept && !matches!(item.said, Said::Import(_)))
        .map(|((item, stood), _)| (item, stood.as_slice()))
        .collect();
    let short = shorter(&held);
    let mut out = String::new();
    // A name as it is given or taken, and the short one it has here.
    let brief = |name: &str, join: &dyn Fn(&str, &str) -> String| match short.get(name) {
        Some(brief) if brief != name => join(brief, name),
        _ => name.to_string(),
    };
    if let Some(beside) = beside.filter(|_| !taken.is_empty()) {
        let imports: Vec<String> =
            taken.iter().map(|name| brief(name, &|brief, name| format!("{name} as {brief}"))).collect();
        let _ = writeln!(out, "import{{{}}}from{}", imports.join(","), crate::js::text(beside.address));
    }
    let mut exports = Vec::new();
    for (item, stood) in &held {
        written(&renamed(&item.tokens, stood, &short), &mut out);
        out.push('\n');
        if let Said::Named { name, given: true } = item.said
            && (gives == Gives::Held || wanted.contains(name))
        {
            exports.push(name);
        }
    }
    // What is given is given by the name the module that gave it said, which who imports it says.
    exports.sort_unstable();
    let said: Vec<String> =
        exports.iter().map(|name| brief(name, &|brief, name| format!("{brief} as {name}"))).collect();
    let _ = writeln!(out, "export{{{}}}", said.join(","));
    Linked { text: out, gives: exports.into_iter().map(str::to_string).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FRONT, KINDS, VALUES};

    #[test]
    fn what_is_written_is_the_words_and_where_a_statement_ends() {
        let source = "// a note\nconst a = 1 // one\nconst  b = a  +  +a\n/* more\n said */\nfunction f(x) {\n  return x\n    .y\n}\nlet c = `a ${ b + 1 } c`\n";
        assert_eq!(compact(source), "let a=1\nlet b=a+ +a\nfunction f(x){return x.y}\nlet c=`a ${b+1} c`\n");
        assert_eq!(
            compact("const r = a / b / c\nconst p = x.replace(/\\s+\\//g, ' ')\n"),
            "let r=a/b/c\nlet p=x.replace(/\\s+\\//g,' ')\n"
        );
        assert_eq!(compact("a = b\n;[c] = d\ni++\n++j\nreturn\nx\n"), "a=b;[c]=d\ni++\n++j\nreturn\nx\n");
        assert_eq!(
            compact("const t = 'it\\'s // no note'\nconst u = \"/* nor this */\"\n"),
            "let t='it\\'s // no note'\nlet u=\"/* nor this */\"\n"
        );
        assert_eq!(
            compact("if (a) b()\nelse c()\nfor (const x of y) z(x)\n"),
            "if(a)b()\nelse c()\nfor(let x of y)z(x)\n"
        );
        assert_eq!(
            compact("const n = 1 .toFixed() + 1.5 + a.b\nconst f = (x) =>\n  x ? 1 : 2\n"),
            "let n=1 .toFixed()+1.5+a.b\nlet f=x=>x?1:2\n"
        );
        assert_eq!(
            compact("const l = [\n  1,\n  f(\n    2,\n  ),\n]\nconst o = { a, }\nconst h = [, 1, ,]\n"),
            "let l=[1,f(2)]\nlet o={a}\nlet h=[,1,,]\n"
        );
    }

    #[test]
    fn what_reads_the_same_in_fewer_letters_is_written_so() {
        let source = "const on = true\n\
             const off = false\n\
             const none = undefined\n\
             const held = { true: 1, false: on, undefined }\n\
             const read = held.true + held?.undefined\n\
             const said = true.toString() + undefined?.length + `${false}` + true[0]\n\
             const power = true ** 2\n\
             const one = (x) => x\n\
             const two = (x, y) => x\n\
             const zero = () => 1\n\
             const open = ({ a }) => a\n\
             const given = (x = 1) => x\n\
             const rest = (...x) => x\n\
             const later = async (x) => x\n\
             const bare = (\n) => 1\n\
             const kept = (async x => x)\n\
             const called = one(on)\n\
             const picked = on ? (x) => !true : (y) => void undefined\n\
             for (const x of [off]) if (x === undefined || !x) two(x)\n";
        assert_eq!(
            compact(source),
            "let on=!0\n\
             let off=!1\n\
             let none=void 0\n\
             let held={true:1,false:on,undefined}\n\
             let read=held.true+held?.undefined\n\
             let said=true.toString()+undefined?.length+`${!1}`+true[0]\n\
             let power=true**2\n\
             let one=x=>x\n\
             let two=(x,y)=>x\n\
             let zero=()=>1\n\
             let open=({a})=>a\n\
             let given=(x=1)=>x\n\
             let rest=(...x)=>x\n\
             let later=async x=>x\n\
             let bare=()=>1\n\
             let kept=(async x=>x)\n\
             let called=one(on)\n\
             let picked=on?x=>!!0:y=>void void 0\n\
             for(let x of[off])if(x===void 0||!x)two(x)\n"
        );
    }

    #[test]
    fn why_a_computation_stops_is_not_written() {
        let source = "export const bail = (why, halts) => why\n\
             export const a = (x) => x || bail('a text', true)\n\
             export const b = (x) => bail(`at ${x ? `in ${x}` : 1} of ${x}`)\n\
             export const c = (x) => bail(x.y, 'kept') + x.bail + bail\n\
             export const d = 'bail'.concat('kept', ('kept'))\n";
        let joined = link(&[source], &BTreeSet::from(["a", "b", "c", "d"]), Gives::Wanted, None).text;
        for (written, times) in [("(0,!0)", 1), ("(0)", 1), (".y,'kept')", 1), ("'bail'.concat('kept',('kept'))", 1)] {
            assert_eq!(joined.matches(written).count(), times, "{written} in {joined}");
        }
        assert!(!joined.contains('`') && !joined.contains("a text"), "{joined}");
    }

    #[test]
    fn a_module_is_what_it_says_at_its_top() {
        let said: Vec<Said> = items("import { a, b } from './x.js'\n// one\nexport const c = (x) => {\n  return a(x)\n}\nconst d = [\n  1,\n]\nexport class E {\n  f() {}\n}\nfunction g() {}\nd.push(2)\n")
            .into_iter()
            .map(|item| item.said)
            .collect();
        assert_eq!(
            said,
            [
                Said::Import(vec!["a", "b"]),
                Said::Named { name: "c", given: true },
                Said::Named { name: "d", given: false },
                Said::Named { name: "E", given: true },
                Said::Named { name: "g", given: false },
                Said::Done,
            ]
        );
    }

    #[test]
    fn the_modules_are_joined_to_what_is_reached() {
        let one = "export const a = 1\nexport const b = () => a\nexport const unused = 3\n";
        let two = "import { b } from './one.js'\nconst c = { unused: b() }\nexport const d = () => c.unused\nexport const e = 5\n";
        let wanted = BTreeSet::from(["d"]);
        assert_eq!(
            link(&[one, two], &wanted, Gives::Held, None).text,
            "let a=1\nlet b=()=>a\nlet c={unused:b()}\nlet d=()=>c.unused\nexport{a,b,d}\n"
        );
        // To a module whose importers are known it gives what they take, and holds the rest for itself.
        assert_eq!(
            link(&[one, two], &wanted, Gives::Wanted, None).text,
            "let a=1\nlet b=()=>a\nlet c={unused:b()}\nlet d=()=>c.unused\nexport{d}\n"
        );
    }

    // What one beside it gives is taken from that one, by the name it gives it and the short one it has here, and
    // neither it nor what it alone reaches is held again; what that one holds and does not give is held here too.
    #[test]
    fn a_module_takes_from_the_one_beside_it_what_that_one_gives() {
        let one = "export const first = 1\nexport const second = () => first\nexport const third = 3\n";
        let two = "import { first, second, third } from './one.js'\nexport const last = () => second() + second() + third + first\n";
        let page = link(&[one], &BTreeSet::from(["second"]), Gives::Wanted, None);
        assert_eq!(page.text, "let a=1\nlet b=()=>a\nexport{b as second}\n");
        let beside = Some(Beside { address: "./page.js", module: &page });
        assert_eq!(
            link(&[one, two], &BTreeSet::from(["last"]), Gives::Wanted, beside).text,
            "import{second as b}from\"./page.js\"\nlet a=1\nlet c=3\nlet d=()=>b()+b()+c+a\nexport{d as last}\n"
        );
    }

    fn joined(source: &str, wanted: &[&str]) -> String {
        link(&[source], &wanted.iter().copied().collect(), Gives::Held, None).text
    }

    // A name is given the shorter name the more it is said; a field keeps its own, after a point, before a colon,
    // and as what a value is called by; and a field said by the name that holds its value is said with both.
    #[test]
    fn a_name_of_the_modules_own_is_written_short_and_the_name_of_a_field_as_it_is() {
        let source = "export const first = (value, other) => {
  const held = { value, kept: other, ...value, [other]: value, run(count) { return count }, 'said': 1 }
  return held.value?.kept + held.run(other)
}
";
        assert_eq!(
            joined(source, &["first"]),
            "let e=(b,a)=>{let c={value:b,kept:a,...b,[a]:b,run(d){return d},'said':1}\nreturn \
             c.value?.kept+c.run(a)}\nexport{e as first}\n"
        );
        // What stands after a colon, or in what is called, is a name, whatever is before it.
        assert_eq!(
            joined("export const pair = (left, right) => ({ a: left(right), b: right ? left : right })\n", &["pair"]),
            "let c=(b,a)=>({a:b(a),b:a?b:a})\nexport{c as pair}\n"
        );
    }

    // A brace after the colon of a `case` opens statements, where one after any other colon opens the fields of a
    // value; what takes a value apart names its fields as a value does, with what each is when it is not there.
    #[test]
    fn a_brace_opens_statements_where_a_statement_is_read_and_fields_elsewhere() {
        let source = "export function pick(kind, rows) {
  switch (kind) {
    case 1: {
      kind = 2
      const { left, right = rows } = rows
      return left ? { left } : { right }
    }
    default: {
      rows = []
      return `${kind} of ${rows.length}`
    }
  }
}
";
        assert_eq!(
            joined(source, &["pick"]),
            "function e(b,a){switch(b){case 1:{b=2\nlet{left:c,right:d=a}=a\nreturn c?{left:c}:{right:d}}\n\
             default:{a=[]\nreturn`${b} of ${a.length}`}}}\nexport{e as pick}\n"
        );
        let source = "export const safe = (run, lost) => {
  try {
    run()
  } catch {
    lost = true
  } finally {
    run = lost
  }
  if (lost) {
    run = 1
  } else {
    lost = run
  }
}
";
        assert_eq!(
            joined(source, &["safe"]),
            "let c=(b,a)=>{try{b()}catch{a=!0}finally{b=a}\nif(a){b=1}else{a=b}}\nexport{c as safe}\n"
        );
        let source = "export const drain = (count) => {
  do {
    count = count - 1
  } while (count > 0)
  return count
}
";
        assert_eq!(joined(source, &["drain"]), "let b=a=>{do{a=a-1}while(a>0)\nreturn a}\nexport{b as drain}\n");
        // Braces that stand alone: after one that opens, after one that closes, and after a semicolon.
        let source = "export const nest = (count) => {
  {
    count = 1
  }
  {
    count = 2
  }
  count = 3; {
    count = 4
  }
  return count
}
";
        assert_eq!(joined(source, &["nest"]), "let b=a=>{{a=1}\n{a=2}\na=3;{a=4}\nreturn a}\nexport{b as nest}\n");
    }

    // A brace in a value of a template opens the fields of a value, and one after a text that is whole opens
    // statements, as it does at the start of a line after any value.
    #[test]
    fn a_brace_in_a_template_opens_fields_and_one_after_a_text_statements() {
        let source = "export const shown = (held) => `${{ held: 1 }.held} of ${held}`
export const twice = (count) => {
  const one = `one`
  {
    count = count + 1
  }
  return one + count
}
";
        assert_eq!(
            joined(source, &["shown", "twice"]),
            "let d=b=>`${{held:1}.held} of ${b}`\nlet e=a=>{let c=`one`\n{a=a+1}\nreturn c+a}\n\
             export{d as shown,e as twice}\n"
        );
    }

    // The words of the language and the names of the browser stay, and so does what a class names in its body.
    #[test]
    fn a_word_of_the_language_and_a_name_of_the_browser_are_written_as_they_are() {
        let source = "export class Jar extends Error {
  label = ''
  constructor(label) {
    super(label)
    this.label = label
  }
  open() {
    return this.label
  }
  shut(open) {
    return open
  }
}
export const fill = (jar) => (jar instanceof Jar ? document.title : undefined)
";
        assert_eq!(
            joined(source, &["Jar", "fill"]),
            "class b extends Error{label=''\nconstructor(a){super(a)\nthis.label=a}\nopen(){return this.label}\n\
             shut(d){return d}}\nlet e=c=>(c instanceof b?document.title:void 0)\nexport{b as Jar,e as fill}\n"
        );
        let source = "export const make = (name, send) => ({
  name,
  location,
  get size() {
    return name.length
  },
  call(args) {
    send({ k: 'call', name, args })
  },
})
";
        assert_eq!(
            joined(source, &["make"]),
            "let d=(a,c)=>({name:a,location,get size(){return a.length},call(b){c({k:'call',name:a,args:b})}})\n\
             export{d as make}\n"
        );
    }

    // The names an item binds, as this test knows a binding: after `const`, `let`, `var`, `function`, or `class`,
    // alone or in what takes a value apart; between the brackets of what a function takes, which `=>` or a brace
    // follows; alone before `=>`; and in the brackets of a `catch`.
    fn bound<'s>(tokens: &[Token<'s>], stood: &[Option<Stands>]) -> BTreeSet<&'s str> {
        let words: Vec<usize> = (0..tokens.len()).filter(|at| tokens[*at].kind != Kind::Line).collect();
        let word = |nth: usize, kind: Kind| words.get(nth).map(|at| &tokens[*at]).filter(|token| token.kind == kind);
        let sign = |nth: usize, signs: &[&str]| word(nth, Kind::Punct).is_some_and(|token| signs.contains(&token.text));
        let said = |nth: usize, said: &[&str]| word(nth, Kind::Word).is_some_and(|token| said.contains(&token.text));
        // Where what opens at a word closes.
        let closes = |from: usize| {
            let mut open = 0usize;
            for (nth, at) in words.iter().enumerate().skip(from) {
                let token = &tokens[*at];
                let (opens, closes) = match token.kind {
                    Kind::Punct => (matches!(token.text, "(" | "[" | "{"), matches!(token.text, ")" | "]" | "}")),
                    Kind::Text => (token.text.ends_with("${"), token.text.starts_with('}')),
                    _ => (false, false),
                };
                open = (open + usize::from(opens)).saturating_sub(usize::from(closes));
                if open == 0 {
                    return nth;
                }
            }
            words.len()
        };
        let mut out = BTreeSet::new();
        let mut names = |from: usize, to: usize| {
            for at in &words[from.min(words.len())..to.min(words.len())] {
                if matches!(stood[*at], Some(Stands::Name | Stands::Both)) {
                    out.insert(tokens[*at].text);
                }
            }
        };
        for nth in 0..words.len() {
            if said(nth, &["const", "let", "var"]) {
                names(nth + 1, if sign(nth + 1, &["{", "["]) { closes(nth + 1) } else { nth + 2 });
            }
            if said(nth, &["function", "class"]) || (word(nth, Kind::Word).is_some() && sign(nth + 1, &["=>"])) {
                names(nth + usize::from(!sign(nth + 1, &["=>"])), nth + 2);
            }
            if sign(nth, &["("]) {
                let end = closes(nth);
                let control = nth > 0 && said(nth - 1, &["if", "for", "while", "switch"]);
                if sign(end + 1, &["=>"]) || (sign(end + 1, &["{"]) && !control) {
                    names(nth + 1, end);
                }
            }
        }
        out
    }

    // Each name the linker writes short is one a module binds: a name no module binds is the browser's, which is
    // to stay as it is, and is said in `BROWSERS`.
    #[test]
    fn each_name_written_short_is_one_the_sources_bind() {
        let mut given: BTreeSet<&str> = BTreeSet::new();
        let mut held: BTreeSet<&str> = BTreeSet::new();
        for source in [KINDS, VALUES, crate::CODEC, FRONT, crate::SESSION, crate::CONNECT, crate::ENGINE_JS] {
            for item in items(source).iter().filter(|item| !matches!(item.said, Said::Import(_))) {
                let stood = standing(&item.tokens);
                held.extend(bound(&item.tokens, &stood));
                for (token, stands) in item.tokens.iter().zip(&stood) {
                    if matches!(stands, Some(Stands::Name | Stands::Both)) && own(token.text) {
                        given.insert(token.text);
                    }
                }
            }
        }
        let unbound: Vec<&&str> = given.difference(&held).collect();
        assert!(unbound.is_empty(), "no module binds {unbound:?}: a name of the browser's is said in BROWSERS");
        // And each name said of the browser is one the sources read: the list says what they use, and no more.
        let read: BTreeSet<&str> =
            [KINDS, VALUES, crate::CODEC, FRONT, crate::SESSION, crate::CONNECT, crate::ENGINE_JS]
                .iter()
                .flat_map(|source| items(source))
                .flat_map(|item| {
                    let stood = standing(&item.tokens);
                    let names = item.tokens.iter().zip(stood).filter(|(_, stands)| *stands == Some(Stands::Name));
                    names.map(|(token, _)| token.text).collect::<Vec<_>>()
                })
                .collect();
        let unread: Vec<&&str> =
            BROWSERS.iter().filter(|name| !read.contains(**name) && !held.contains(**name)).collect();
        assert!(unread.is_empty(), "no source reads {unread:?}");
    }

    // No short name is a word that is kept, and no two names are given one.
    #[test]
    fn the_short_names_are_each_another_and_none_a_word_that_is_kept() {
        let names: Vec<String> = short_names().take(4000).collect();
        let apart: BTreeSet<&String> = names.iter().collect();
        assert_eq!(apart.len(), names.len());
        assert!(names.iter().all(|name| own(name)));
        assert_eq!(&names[..3], ["a", "b", "c"]);
        assert!(!names.contains(&"do".to_string()) && !names.contains(&"in".to_string()), "a word of the language");
        assert!(names.iter().all(|name| name.len() <= 3));
    }

    // The form the linker reads the sources in: it is what lets it join them by their words alone.
    #[test]
    fn the_sources_are_written_as_the_linker_reads_them() {
        let modules = [
            ("kinds.js", KINDS),
            ("values.js", VALUES),
            ("front.js", FRONT),
            ("codec.js", crate::CODEC),
            ("session.js", crate::SESSION),
            ("connect.js", crate::CONNECT),
            ("engine.js", crate::ENGINE_JS),
        ];
        let mut tops: BTreeMap<&str, &str> = BTreeMap::new();
        for (file, source) in modules {
            for item in items(source) {
                match item.said {
                    Said::Done => panic!("{file} does something as it is read: {:?}", item.tokens.first()),
                    Said::Named { name, .. } => {
                        assert_eq!(tops.insert(name, file), None, "{name} is named at the top of two modules");
                    }
                    Said::Import(_) => {
                        assert!(
                            !item.tokens.iter().any(|token| token.text == "as" || token.text == "*"),
                            "{file} imports a name as another"
                        );
                    }
                }
            }
        }
        // A name one module says at its top is, in another, that name imported, or the name of a field.
        for (file, source) in modules {
            let all = items(source);
            let own: BTreeSet<&str> = all
                .iter()
                .flat_map(|item| match &item.said {
                    Said::Import(names) => names.clone(),
                    Said::Named { name, .. } => vec![*name],
                    Said::Done => Vec::new(),
                })
                .collect();
            for item in all.iter().filter(|item| !matches!(item.said, Said::Import(_))) {
                for word in read_by(item, &standing(&item.tokens)) {
                    if let Some(other) = tops.get(word) {
                        assert!(
                            own.contains(word),
                            "{file} says {word}, which {other} names at its top, and does not import it"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_whole_of_the_sources_joined_is_each_of_them_written() {
        let all: BTreeSet<&str> = [KINDS, VALUES, FRONT]
            .iter()
            .flat_map(|source| items(source))
            .filter_map(|item| match item.said {
                Said::Named { name, given: true } => Some(name),
                _ => None,
            })
            .collect();
        let joined = link(&[KINDS, VALUES, FRONT], &all, Gives::Held, None).text;
        assert!(!joined.contains("import"), "a joined module imports nothing");
        assert!(!joined.contains("//") || joined.contains("http://"), "no comment is left");
        assert!(joined.len() * 2 < KINDS.len() + VALUES.len() + FRONT.len() * 2);
    }
}
