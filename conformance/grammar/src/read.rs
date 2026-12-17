//! The grammar of docs/spec/grammar.md as it is written: its rules, read from its blocks of `ebnf`. The notation is
//! the one that file says.

use indexmap::IndexMap;

/// How often a part comes: `?`, `*`, or `+`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// `?`: once or not at all.
    Maybe,
    /// `*`: any number of times.
    Any,
    /// `+`: once or more.
    Many,
}

impl Op {
    /// The mark the notation writes it with.
    #[must_use]
    pub fn mark(self) -> char {
        match self {
            Op::Maybe => '?',
            Op::Any => '*',
            Op::Many => '+',
        }
    }

    fn of(mark: char) -> Option<Op> {
        match mark {
            '?' => Some(Op::Maybe),
            '*' => Some(Op::Any),
            '+' => Some(Op::Many),
            _ => None,
        }
    }
}

/// A set of characters: its ranges, each from one code point to another, both in it.
pub type Ranges = Vec<(u32, u32)>;

/// The mark before a part of a sequence of a rule of the language: `~` for the same line, `/` for a later one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    /// `~`
    Line,
    /// `/`
    Later,
}

/// A part of a rule as written.
#[derive(Clone, Debug)]
pub enum Written {
    /// A text; `prefix` is `"on"...`, every text that starts with it, written only after `-`.
    Lit {
        /// The text.
        s: String,
        /// Whether it is every text that starts with it.
        prefix: bool,
    },
    /// A set of characters.
    Class {
        /// Its ranges.
        ranges: Ranges,
        /// Whether it is every character but those.
        negated: bool,
    },
    /// A rule, with the rules it is given.
    Ref {
        /// Its name.
        name: String,
        /// The rules it is given.
        args: Vec<Written>,
    },
    /// `NOTHING`, which a rule that takes rules is given for a part it leaves out.
    Nothing,
    /// `inline(...)`: what it holds, on one line.
    Inline(Box<Written>),
    /// `word - keyword`.
    Diff {
        /// The word.
        base: Box<Written>,
        /// The texts it does not take.
        minus: Box<Written>,
    },
    /// Choices.
    Alt(Vec<Written>),
    /// Parts one after another.
    Seq(Vec<Written>),
    /// A part with how often it comes.
    Rep {
        /// How often.
        op: Op,
        /// The part.
        item: Box<Written>,
    },
    /// A part with the mark before it.
    Gap {
        /// The mark.
        mark: Mark,
        /// The part.
        item: Box<Written>,
    },
}

/// A rule as written. `exact` is a rule of characters, `:=`, whose parts follow each other with nothing between them.
#[derive(Clone, Debug)]
pub struct WrittenRule {
    /// Its name.
    pub name: String,
    /// The names of the rules it takes.
    pub params: Vec<String>,
    /// Whether it is written with `:=`.
    pub exact: bool,
    /// What it is.
    pub body: Written,
    /// The line of the specification it starts on.
    pub line: usize,
}

/// The rules of the blocks of `ebnf` of a specification, in the order they are written.
///
/// # Errors
/// What of the notation a rule breaks, with its line.
pub fn read_grammar(markdown: &str) -> Result<IndexMap<String, WrittenRule>, String> {
    let mut rules: IndexMap<String, WrittenRule> = IndexMap::new();
    let mut in_block = false;
    let mut current: Option<(String, usize)> = None;
    let flush =
        |current: &mut Option<(String, usize)>, rules: &mut IndexMap<String, WrittenRule>| -> Result<(), String> {
            let Some((text, line)) = current.take() else { return Ok(()) };
            let rule = read_rule(&text, line)?;
            if rules.contains_key(&rule.name) {
                return Err(format!("grammar.md:{line}: {} is written twice", rule.name));
            }
            rules.insert(rule.name.clone(), rule);
            Ok(())
        };
    for (index, raw) in markdown.split('\n').enumerate() {
        if raw.starts_with("```") {
            if in_block {
                flush(&mut current, &mut rules)?;
            }
            in_block = !in_block && raw.trim() == "```ebnf";
            continue;
        }
        if !in_block {
            continue;
        }
        let line = strip_comment(raw);
        if line.trim().is_empty() {
            continue;
        }
        if line.starts_with(char::is_whitespace) {
            let Some((text, _)) = current.as_mut() else {
                return Err(format!("grammar.md:{}: a line that goes on a rule follows one", index + 1));
            };
            text.push(' ');
            text.push_str(line.trim());
            continue;
        }
        flush(&mut current, &mut rules)?;
        current = Some((line.to_string(), index + 1));
    }
    if in_block {
        return Err("grammar.md: a block of ebnf is not closed".to_string());
    }
    Ok(rules)
}

// A comment starts at a `#` that is not inside a text or a set of characters.
fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    let mut set = false;
    let mut chars = line.char_indices();
    while let Some((i, ch)) = chars.next() {
        if ch == '\\' && (quoted || set) {
            chars.next();
            continue;
        }
        if !set && ch == '"' {
            quoted = !quoted;
        } else if !quoted && ch == '[' {
            set = true;
        } else if set && ch == ']' {
            set = false;
        } else if !quoted && !set && ch == '#' {
            return &line[..i];
        }
    }
    line
}

// `close` is a `(` written right after what comes before it: after a name, it gives the rule its rules.
#[derive(Debug)]
enum Token {
    Name(String),
    Lit(String),
    Class(Ranges, bool),
    Sym(&'static str, bool),
}

fn read_rule(text: &str, line: usize) -> Result<WrittenRule, String> {
    let head = || format!("grammar.md:{line}: a rule starts with its name, then = or :=");
    let chars: Vec<char> = text.chars().collect();
    let name_end = |from: usize| {
        let mut at = from;
        if at < chars.len() && (chars[at].is_ascii_lowercase() || chars[at] == '_') {
            at += 1;
            while at < chars.len() && (chars[at].is_ascii_lowercase() || chars[at].is_ascii_digit() || chars[at] == '_')
            {
                at += 1;
            }
        }
        at
    };
    let mut at = name_end(0);
    if at == 0 {
        return Err(head());
    }
    let name: String = chars[..at].iter().collect();
    let mut params = Vec::new();
    if chars.get(at) == Some(&'(') {
        let close = chars[at..].iter().position(|&c| c == ')').map(|p| p + at).ok_or_else(head)?;
        for param in chars[at + 1..close].iter().collect::<String>().split(',') {
            let param = param.trim();
            let ok = !param.is_empty()
                && param.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
                && param.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !ok {
                return Err(head());
            }
            params.push(param.to_string());
        }
        at = close + 1;
    }
    while at < chars.len() && chars[at].is_whitespace() {
        at += 1;
    }
    let exact = chars.get(at) == Some(&':') && chars.get(at + 1) == Some(&'=');
    if exact {
        at += 2;
    } else if chars.get(at) == Some(&'=') {
        at += 1;
    } else {
        return Err(head());
    }
    let tokens = tokenize(&chars[at..], line)?;
    let mut reader = Reader { tokens: &tokens, i: 0, line };
    let body = reader.alternatives()?;
    reader.end()?;
    Ok(WrittenRule { name, params, exact, body, line })
}

fn tokenize(text: &[char], line: usize) -> Result<Vec<Token>, String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let ch = text[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_alphabetic() || ch == '_' {
            let start = i;
            while i < text.len() && (text[i].is_ascii_alphanumeric() || text[i] == '_') {
                i += 1;
            }
            out.push(Token::Name(text[start..i].iter().collect()));
            continue;
        }
        if ch == '"' {
            let mut s = String::new();
            i += 1;
            while i < text.len() && text[i] != '"' {
                if text[i] == '\\' {
                    let (cp, used) = escape(text, i, line)?;
                    s.push(cp);
                    i += used;
                } else {
                    s.push(text[i]);
                    i += 1;
                }
            }
            if text.get(i) != Some(&'"') {
                return Err(format!("grammar.md:{line}: a text is not closed"));
            }
            i += 1;
            out.push(Token::Lit(s));
            continue;
        }
        if ch == '[' {
            i += 1;
            let negated = text.get(i) == Some(&'^');
            if negated {
                i += 1;
            }
            let mut chars = Vec::new();
            let mut ranges = Vec::new();
            let mut first = true;
            let one = |i: &mut usize| -> Result<u32, String> {
                if text[*i] == '\\' {
                    let (c, used) = escape(text, *i, line)?;
                    *i += used;
                    Ok(u32::from(c))
                } else {
                    *i += 1;
                    Ok(u32::from(text[*i - 1]))
                }
            };
            while i < text.len() && (text[i] != ']' || first) {
                first = false;
                let cp = one(&mut i)?;
                if text.get(i) == Some(&'-') && text.get(i + 1) != Some(&']') {
                    i += 1;
                    let to = one(&mut i)?;
                    ranges.push((cp, to));
                } else {
                    chars.push(cp);
                }
            }
            if text.get(i) != Some(&']') {
                return Err(format!("grammar.md:{line}: a set of characters is not closed"));
            }
            i += 1;
            ranges.extend(chars.into_iter().map(|c| (c, c)));
            out.push(Token::Class(ranges, negated));
            continue;
        }
        if text[i..].starts_with(&['.', '.', '.']) {
            out.push(Token::Sym("...", false));
            i += 3;
            continue;
        }
        let sym = match ch {
            '(' => "(",
            ')' => ")",
            '|' => "|",
            '?' => "?",
            '*' => "*",
            '+' => "+",
            '-' => "-",
            '~' => "~",
            '/' => "/",
            ',' => ",",
            _ => return Err(format!("grammar.md:{line}: {ch} is not of the notation")),
        };
        out.push(Token::Sym(sym, i > 0 && !text[i - 1].is_whitespace()));
        i += 1;
    }
    Ok(out)
}

fn escape(text: &[char], i: usize, line: usize) -> Result<(char, usize), String> {
    let n = text.get(i + 1).copied();
    let simple = match n {
        Some('n') => Some('\n'),
        Some('r') => Some('\r'),
        Some('t') => Some('\t'),
        Some(c @ ('\\' | '"' | ']' | '[' | '-' | '^')) => Some(c),
        _ => None,
    };
    if let Some(c) = simple {
        return Ok((c, 2));
    }
    if n == Some('u') && text.get(i + 2) == Some(&'{') {
        let digits: String = text[i + 3..].iter().take_while(|c| c.is_ascii_hexdigit()).collect();
        if !digits.is_empty() && text.get(i + 3 + digits.len()) == Some(&'}') {
            let cp = u32::from_str_radix(&digits, 16).ok().and_then(char::from_u32);
            if let Some(cp) = cp {
                return Ok((cp, digits.len() + 4));
            }
        }
    }
    Err(format!("grammar.md:{line}: \\{} is not an escape of the notation", n.map(String::from).unwrap_or_default()))
}

struct Reader<'a> {
    tokens: &'a [Token],
    i: usize,
    line: usize,
}

impl Reader<'_> {
    fn is_sym(&self, s: &str) -> bool {
        matches!(self.tokens.get(self.i), Some(Token::Sym(t, _)) if *t == s)
    }

    fn expect(&mut self, s: &str) -> Result<(), String> {
        if !self.is_sym(s) {
            return Err(format!("grammar.md:{}: expected {s}", self.line));
        }
        self.i += 1;
        Ok(())
    }

    fn end(&self) -> Result<(), String> {
        match self.tokens.get(self.i) {
            Some(token) => Err(format!("grammar.md:{}: unexpected {}", self.line, said(token))),
            None => Ok(()),
        }
    }

    fn alternatives(&mut self) -> Result<Written, String> {
        let mut items = vec![self.sequence()?];
        while self.is_sym("|") {
            self.i += 1;
            items.push(self.sequence()?);
        }
        Ok(if items.len() == 1 { items.pop().expect("one") } else { Written::Alt(items) })
    }

    fn sequence(&mut self) -> Result<Written, String> {
        let mut items = Vec::new();
        loop {
            match self.tokens.get(self.i) {
                None | Some(Token::Sym("|" | ")" | ",", _)) => break,
                Some(Token::Sym(mark @ ("~" | "/"), _)) => {
                    let mark = if *mark == "~" { Mark::Line } else { Mark::Later };
                    self.i += 1;
                    items.push(Written::Gap { mark, item: Box::new(self.difference()?) });
                }
                Some(_) => items.push(self.difference()?),
            }
        }
        if items.is_empty() {
            return Err(format!("grammar.md:{}: an empty choice", self.line));
        }
        Ok(if items.len() == 1 { items.pop().expect("one") } else { Written::Seq(items) })
    }

    fn difference(&mut self) -> Result<Written, String> {
        let base = self.repeated()?;
        if !self.is_sym("-") {
            return Ok(base);
        }
        self.i += 1;
        Ok(Written::Diff { base: Box::new(base), minus: Box::new(self.repeated()?) })
    }

    fn repeated(&mut self) -> Result<Written, String> {
        let mut item = self.primary()?;
        while let Some(Token::Sym(s, _)) = self.tokens.get(self.i) {
            let Some(op) = s.chars().next().filter(|_| s.len() == 1).and_then(Op::of) else { break };
            item = Written::Rep { op, item: Box::new(item) };
            self.i += 1;
        }
        Ok(item)
    }

    fn primary(&mut self) -> Result<Written, String> {
        let Some(token) = self.tokens.get(self.i) else {
            return Err(format!("grammar.md:{}: a rule ends too soon", self.line));
        };
        self.i += 1;
        match token {
            Token::Lit(s) => {
                let prefix = self.is_sym("...");
                if prefix {
                    self.i += 1;
                }
                Ok(Written::Lit { s: s.clone(), prefix })
            }
            Token::Class(ranges, negated) => Ok(Written::Class { ranges: ranges.clone(), negated: *negated }),
            Token::Sym("(", _) => {
                let inner = self.alternatives()?;
                self.expect(")")?;
                Ok(inner)
            }
            Token::Name(name) => {
                if name == "NOTHING" {
                    return Ok(Written::Nothing);
                }
                let mut args = Vec::new();
                if matches!(self.tokens.get(self.i), Some(Token::Sym("(", true))) {
                    self.i += 1;
                    loop {
                        args.push(self.alternatives()?);
                        if self.is_sym(",") {
                            self.i += 1;
                            continue;
                        }
                        break;
                    }
                    self.expect(")")?;
                }
                if name == "inline" {
                    if args.len() != 1 {
                        return Err(format!("grammar.md:{}: inline takes one rule", self.line));
                    }
                    return Ok(Written::Inline(Box::new(args.pop().expect("one"))));
                }
                Ok(Written::Ref { name: name.clone(), args })
            }
            Token::Sym(..) => Err(format!("grammar.md:{}: unexpected {}", self.line, said(token))),
        }
    }
}

fn said(token: &Token) -> String {
    match token {
        Token::Name(s) | Token::Lit(s) => s.clone(),
        Token::Class(..) => String::new(),
        Token::Sym(s, _) => (*s).to_string(),
    }
}
