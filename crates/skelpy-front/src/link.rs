//! What a page downloads of what its screens are drawn with: one module that holds only what the screens of a
//! program reach, written without its comments and without the spaces a reader needs (docs/design/compiled.md, "What
//! a page downloads").
//!
//! It reads JavaScript as its words, and no further. That is enough because the sources it links are this crate's
//! own (`js/`), written to a form a test holds them to: each thing a module says at its top is one declaration that
//! starts its line, `const`, `let`, `function`, or `class`, with one name; a module imports a name as it is; and a
//! name one module says at its top means nothing else in another.

use std::collections::{BTreeMap, BTreeSet};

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
    written(&read(source), &mut out);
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

// A module as the things it says at its top, each from a word that starts a line outside every bracket to the next.
fn items(source: &str) -> Vec<Item<'_>> {
    let tokens = read(source);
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

// The names an item reads: each word of it that is not the name of a field, which comes after a point, or before a
// colon at the start of what braces or a comma open.
fn read_by<'a, 's>(item: &'a Item<'s>) -> impl Iterator<Item = &'s str> + 'a {
    let words: Vec<&Token> = item.tokens.iter().filter(|token| token.kind != Kind::Line).collect();
    let sign = |token: Option<&&Token>, signs: &[&str]| {
        token.is_some_and(|token| token.kind == Kind::Punct && signs.contains(&token.text))
    };
    (0..words.len()).filter_map(move |at| {
        let before = at.checked_sub(1).and_then(|before| words.get(before));
        let field = sign(before, &[".", "?."]) || (sign(before, &["{", ","]) && sign(words.get(at + 1), &[":"]));
        (words[at].kind == Kind::Word && !field).then_some(words[at].text)
    })
}

/// The modules joined to one that holds what `wanted` names and what that reaches, in the order the modules are
/// given in, which is the order a browser reads them in when each imports the ones before it. It gives each thing it
/// holds that a module gave.
pub(crate) fn link(modules: &[&str], wanted: &BTreeSet<&str>) -> String {
    let all: Vec<Item> = modules.iter().flat_map(|module| items(module)).collect();
    let named: BTreeMap<&str, usize> = all
        .iter()
        .enumerate()
        .filter_map(|(at, item)| match item.said {
            Said::Named { name, .. } => Some((name, at)),
            _ => None,
        })
        .collect();
    // What is done as a module is read is kept, and what it reads with it.
    let mut kept = vec![false; all.len()];
    let mut reach: Vec<usize> = wanted.iter().filter_map(|name| named.get(name).copied()).collect();
    reach.extend(all.iter().enumerate().filter(|(_, item)| item.said == Said::Done).map(|(at, _)| at));
    while let Some(at) = reach.pop() {
        if std::mem::replace(&mut kept[at], true) {
            continue;
        }
        reach.extend(read_by(&all[at]).filter_map(|name| named.get(name).copied()).filter(|read| !kept[*read]));
    }
    let mut out = String::new();
    let mut given = Vec::new();
    for (item, _) in all.iter().zip(&kept).filter(|(item, kept)| **kept && !matches!(item.said, Said::Import(_))) {
        written(&item.tokens, &mut out);
        out.push('\n');
        if let Said::Named { name, given: true } = item.said {
            given.push(name);
        }
    }
    given.sort_unstable();
    out.push_str("export{");
    out.push_str(&given.join(","));
    out.push_str("}\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FRONT, KINDS, VALUES};

    #[test]
    fn what_is_written_is_the_words_and_where_a_statement_ends() {
        let source = "// a note\nconst a = 1 // one\nconst  b = a  +  +a\n/* more\n said */\nfunction f(x) {\n  return x\n    .y\n}\nlet c = `a ${ b + 1 } c`\n";
        assert_eq!(compact(source), "const a=1\nconst b=a+ +a\nfunction f(x){return x.y}\nlet c=`a ${b+1} c`\n");
        assert_eq!(
            compact("const r = a / b / c\nconst p = x.replace(/\\s+\\//g, ' ')\n"),
            "const r=a/b/c\nconst p=x.replace(/\\s+\\//g,' ')\n"
        );
        assert_eq!(compact("a = b\n;[c] = d\ni++\n++j\nreturn\nx\n"), "a=b;[c]=d\ni++\n++j\nreturn\nx\n");
        assert_eq!(
            compact("const t = 'it\\'s // no note'\nconst u = \"/* nor this */\"\n"),
            "const t='it\\'s // no note'\nconst u=\"/* nor this */\"\n"
        );
        assert_eq!(
            compact("if (a) b()\nelse c()\nfor (const x of y) z(x)\n"),
            "if(a)b()\nelse c()\nfor(const x of y)z(x)\n"
        );
        assert_eq!(
            compact("const n = 1 .toFixed() + 1.5 + a.b\nconst f = (x) =>\n  x ? 1 : 2\n"),
            "const n=1 .toFixed()+1.5+a.b\nconst f=(x)=>x?1:2\n"
        );
        assert_eq!(
            compact("const l = [\n  1,\n  f(\n    2,\n  ),\n]\nconst o = { a, }\nconst h = [, 1, ,]\n"),
            "const l=[1,f(2)]\nconst o={a}\nconst h=[,1,,]\n"
        );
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
            link(&[one, two], &wanted),
            "const a=1\nconst b=()=>a\nconst c={unused:b()}\nconst d=()=>c.unused\nexport{a,b,d}\n"
        );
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
                for word in read_by(item) {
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
        let joined = link(&[KINDS, VALUES, FRONT], &all);
        assert!(!joined.contains("import"), "a joined module imports nothing");
        assert!(!joined.contains("//") || joined.contains("http://"), "no comment is left");
        assert!(joined.len() * 2 < KINDS.len() + VALUES.len() + FRONT.len() * 2);
    }
}
