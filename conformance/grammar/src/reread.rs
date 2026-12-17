//! The published grammars read back, as GBNF and as Lark write them, into the rules they hold, so the tests can see
//! that a file says what the specification makes, character for character.

use indexmap::IndexMap;

use crate::core::{Node, effective};
use crate::read::Op;

/// The rules a published grammar of GBNF holds, by their names as it writes them.
///
/// # Errors
/// What of the file is not a rule as GBNF writes it.
pub fn reread_gbnf(text: &str) -> Result<IndexMap<String, Node>, String> {
    reread(text, " ::= ", &|body, i| set_at(body, i))
}

/// The Lark grammar read back.
pub struct Lark {
    /// Its rules, by their names, with the parts named with `_` put back where they are named.
    pub rules: IndexMap<String, Node>,
    /// Its terminals, each with its pattern as it is written.
    pub terminals: IndexMap<String, String>,
}

/// The rules of the Lark grammar, and its terminals.
///
/// # Errors
/// What of the file is not a rule as Lark writes it.
pub fn reread_lark(text: &str) -> Result<Lark, String> {
    let mut terminals = IndexMap::new();
    let mut rest = Vec::new();
    for line in text.split('\n') {
        let terminal = line.split_once(": /").filter(|(name, pattern)| {
            name.starts_with(|c: char| c.is_ascii_uppercase())
                && name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
                && pattern.ends_with('/')
        });
        if let Some((name, pattern)) = terminal {
            terminals.insert(name.to_string(), pattern[..pattern.len() - 1].to_string());
        } else {
            rest.push(line);
        }
    }
    let rules = reread(&rest.join("\n"), ": ", &|body, i| {
        if body.get(i) != Some(&'/') || body.get(i + 1) != Some(&'[') {
            return Err(format!(
                "a pattern of this grammar is one set: {}",
                body[i..].iter().take(20).collect::<String>()
            ));
        }
        let (node, end) = set_at(body, i + 1)?;
        if body.get(end) != Some(&'/') {
            return Err("a pattern is not closed".to_string());
        }
        Ok((node, end + 1))
    })?;
    let kept = rules
        .iter()
        .filter(|(name, _)| !name.starts_with('_'))
        .map(|(name, body)| (name.clone(), put(body, &rules)))
        .collect();
    Ok(Lark { rules: kept, terminals })
}

// The rules named with `_` are parts of the rules that name them, put back where they are named.
fn put(node: &Node, rules: &IndexMap<String, Node>) -> Node {
    match node {
        Node::Ref(name) if name.starts_with('_') => put(&rules[name], rules),
        Node::Seq(items) => Node::Seq(items.iter().map(|item| put(item, rules)).collect()),
        Node::Alt(items) => Node::Alt(items.iter().map(|item| put(item, rules)).collect()),
        Node::Rep { op, item } => Node::Rep { op: *op, item: Box::new(put(item, rules)) },
        other => other.clone(),
    }
}

type Pattern<'a> = &'a dyn Fn(&[char], usize) -> Result<(Node, usize), String>;

fn reread(text: &str, said: &str, pattern: Pattern) -> Result<IndexMap<String, Node>, String> {
    let mut rules = IndexMap::new();
    for line in text.split('\n') {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, body)) = line.split_once(said) else {
            return Err(format!("not a rule: {}", line.chars().take(40).collect::<String>()));
        };
        let body: Vec<char> = body.chars().collect();
        let mut reader = Reader { text: &body, i: 0, pattern };
        rules.insert(name.to_string(), reader.all()?);
    }
    Ok(rules)
}

fn escaped(text: &[char], i: usize) -> (u32, usize) {
    let n = text[i + 1];
    let digits = |from: usize, count: usize| {
        u32::from_str_radix(&text[from..from + count].iter().collect::<String>(), 16).expect("hexadecimal digits")
    };
    match n {
        'n' => (10, i + 2),
        'r' => (13, i + 2),
        't' => (9, i + 2),
        'x' => (digits(i + 2, 2), i + 4),
        'u' => (digits(i + 2, 4), i + 6),
        'U' => (digits(i + 2, 8), i + 10),
        other => (u32::from(other), i + 2),
    }
}

// A set at `[`, as GBNF or Python's patterns read it; the place after its `]`.
fn set_at(text: &[char], i: usize) -> Result<(Node, usize), String> {
    let mut at = i + 1;
    let negated = text.get(at) == Some(&'^');
    if negated {
        at += 1;
    }
    let mut ranges = Vec::new();
    let one = |at: &mut usize| {
        if text[*at] == '\\' {
            let (cp, next) = escaped(text, *at);
            *at = next;
            cp
        } else {
            *at += 1;
            u32::from(text[*at - 1])
        }
    };
    while text.get(at) != Some(&']') {
        if at >= text.len() {
            return Err("a set is not closed".to_string());
        }
        let a = one(&mut at);
        if text.get(at) == Some(&'-') && text.get(at + 1) != Some(&']') {
            at += 1;
            ranges.push((a, one(&mut at)));
        } else {
            ranges.push((a, a));
        }
    }
    Ok((Node::Class { ranges: effective(&ranges, negated), negated: false }, at + 1))
}

struct Reader<'a> {
    text: &'a [char],
    i: usize,
    pattern: Pattern<'a>,
}

impl Reader<'_> {
    fn all(&mut self) -> Result<Node, String> {
        let node = self.alternatives()?;
        self.space();
        if self.i < self.text.len() {
            return Err(format!("unexpected {}", self.text[self.i..].iter().take(20).collect::<String>()));
        }
        Ok(node)
    }

    fn space(&mut self) {
        while self.text.get(self.i) == Some(&' ') {
            self.i += 1;
        }
    }

    fn alternatives(&mut self) -> Result<Node, String> {
        let mut items = vec![self.sequence()?];
        self.space();
        while self.text.get(self.i) == Some(&'|') {
            self.i += 1;
            items.push(self.sequence()?);
            self.space();
        }
        Ok(if items.len() == 1 { items.pop().expect("one") } else { Node::Alt(items) })
    }

    fn sequence(&mut self) -> Result<Node, String> {
        let mut items = Vec::new();
        loop {
            self.space();
            match self.text.get(self.i) {
                None | Some('|' | ')') => break,
                Some(_) => items.push(self.repeated()?),
            }
        }
        Ok(if items.len() == 1 { items.pop().expect("one") } else { Node::Seq(items) })
    }

    fn repeated(&mut self) -> Result<Node, String> {
        let mut node = self.primary()?;
        loop {
            let op = match self.text.get(self.i) {
                Some('?') => Op::Maybe,
                Some('*') => Op::Any,
                Some('+') => Op::Many,
                _ => break,
            };
            node = Node::Rep { op, item: Box::new(node) };
            self.i += 1;
        }
        Ok(node)
    }

    fn primary(&mut self) -> Result<Node, String> {
        match self.text[self.i] {
            '(' => {
                self.i += 1;
                let inner = self.alternatives()?;
                if self.text.get(self.i) != Some(&')') {
                    return Err("a group is not closed".to_string());
                }
                self.i += 1;
                Ok(inner)
            }
            '"' => {
                let mut s = String::new();
                self.i += 1;
                while self.text.get(self.i).is_some_and(|&c| c != '"') {
                    if self.text[self.i] == '\\' {
                        let (cp, next) = escaped(self.text, self.i);
                        s.push(char::from_u32(cp).ok_or("not a character")?);
                        self.i = next;
                    } else {
                        s.push(self.text[self.i]);
                        self.i += 1;
                    }
                }
                self.i += 1;
                Ok(Node::Lit(s))
            }
            '[' | '/' => {
                let (node, end) = (self.pattern)(self.text, self.i)?;
                self.i = end;
                Ok(node)
            }
            _ => {
                let start = self.i;
                while self.text.get(self.i).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-') {
                    self.i += 1;
                }
                if start == self.i {
                    return Err(format!("unexpected {}", self.text[self.i..].iter().take(20).collect::<String>()));
                }
                Ok(Node::Ref(self.text[start..self.i].iter().collect()))
            }
        }
    }
}
