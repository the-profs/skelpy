//! The published grammars: GBNF, which llama.cpp reads, one for each kind of file, and Lark, one for all three. Both
//! are the rules of the core as they are, so a decoder held by either takes what the recognizer takes.

use std::collections::{HashMap, HashSet};

use indexmap::IndexMap;

use crate::core::{Core, Dfa, MAX_CODE_POINT, Node, automaton_of, effective};
use crate::read::{Op, Ranges};

fn head(form: &str) -> String {
    [
        format!("# The grammar of Skelpy, as {form}. Made by conformance/grammar from docs/spec/grammar.md, which is where"),
        "# it is written; do not change this file, change that one. A text this grammar takes parses, but for the rules"
            .to_string(),
        "# the specification lists as held by the compiler.".to_string(),
    ]
    .join("\n")
}

/// The rules a rule reaches, in the order they are first named from it.
#[must_use]
pub fn reached(core: &Core, entries: &[&str]) -> Vec<String> {
    fn visit(core: &Core, node: &Node, seen: &mut HashSet<String>, out: &mut Vec<String>) {
        match node {
            Node::Ref(name) => {
                if seen.insert(name.clone()) {
                    out.push(name.clone());
                    visit(core, &core.rules[name], seen, out);
                }
            }
            Node::Seq(items) | Node::Alt(items) => {
                for item in items {
                    visit(core, item, seen, out);
                }
            }
            Node::Rep { item, .. } => visit(core, item, seen, out),
            _ => {}
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        visit(core, &Node::Ref((*entry).to_string()), &mut seen, &mut out);
    }
    out
}

/// A part without the empty: a choice of nothing becomes a part that may be left out.
///
/// # Panics
/// Never: a choice of one is that one.
#[must_use]
pub fn plain(node: &Node) -> Option<Node> {
    match node {
        Node::Empty => None,
        Node::Seq(items) => {
            let mut items: Vec<Node> = items.iter().filter_map(plain).collect();
            match items.len() {
                0 => None,
                1 => items.pop(),
                _ => Some(Node::Seq(items)),
            }
        }
        Node::Alt(items) => {
            let all = items.len();
            let mut kept: Vec<Node> = items.iter().filter_map(plain).collect();
            if kept.is_empty() {
                return None;
            }
            let fewer = kept.len() < all;
            let body = if kept.len() == 1 { kept.pop().expect("one") } else { Node::Alt(kept) };
            Some(if fewer { Node::Rep { op: Op::Maybe, item: Box::new(body) } } else { body })
        }
        Node::Rep { op, item } => {
            let item = plain(item)?;
            // `(x?)*` is `x*`, and `(x?)?` is `x?`.
            if let Node::Rep { op: Op::Maybe, item: inner } = item {
                return Some(Node::Rep { op: if *op == Op::Many { Op::Any } else { *op }, item: inner });
            }
            Some(Node::Rep { op: *op, item: Box::new(item) })
        }
        other => Some(other.clone()),
    }
}

/// How a published grammar writes a rule's name, a text, and a set of characters.
pub struct Form<'a> {
    /// A rule's name.
    pub name: &'a dyn Fn(&str) -> String,
    /// A text.
    pub lit: fn(&str) -> String,
    /// A set of characters.
    pub cls: fn(&[(u32, u32)], bool) -> String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Inside {
    Top,
    Seq,
    Rep,
}

fn write(node: &Node, form: &Form, inside: Inside) -> String {
    match node {
        Node::Lit(s) => (form.lit)(s),
        Node::Class { ranges, negated } => (form.cls)(ranges, *negated),
        Node::Ref(name) => (form.name)(name),
        Node::Seq(items) => {
            let text = items.iter().map(|item| write(item, form, Inside::Seq)).collect::<Vec<_>>().join(" ");
            if inside == Inside::Rep { format!("({text})") } else { text }
        }
        Node::Alt(items) => {
            let text = items.iter().map(|item| write(item, form, Inside::Top)).collect::<Vec<_>>().join(" | ");
            if inside == Inside::Top { text } else { format!("({text})") }
        }
        Node::Rep { op, item } => format!("{}{}", write(item, form, Inside::Rep), op.mark()),
        Node::Empty => panic!("an empty part is written as its absence"),
    }
}

// A character in a text or a set, escaped where the form needs it, and every one that is not printable ASCII.
fn escape_char(cp: u32, special: &str) -> String {
    let ch = char::from_u32(cp);
    if let Some(ch) = ch
        && special.contains(ch)
    {
        return format!("\\{ch}");
    }
    match cp {
        10 => "\\n".to_string(),
        13 => "\\r".to_string(),
        9 => "\\t".to_string(),
        32..127 => ch.expect("a character").to_string(),
        0x1_0000.. => format!("\\U{cp:08X}"),
        _ => format!("\\u{cp:04X}"),
    }
}

// A set is written as it is, or as what it leaves out when that is shorter.
fn set_body(ranges: &[(u32, u32)], negated: bool, special: &str) -> (bool, String) {
    let set = effective(ranges, negated);
    let outside = effective(&set, true);
    let use_negated = outside.len() < set.len()
        || set.last().is_some_and(|last| last.1 == MAX_CODE_POINT && outside.len() <= set.len());
    let written = if use_negated { &outside } else { &set };
    let body = written
        .iter()
        .map(|&(a, b)| {
            if a == b {
                escape_char(a, special)
            } else {
                format!("{}-{}", escape_char(a, special), escape_char(b, special))
            }
        })
        .collect::<String>();
    (use_negated, body)
}

fn lit(s: &str) -> String {
    format!("\"{}\"", s.chars().map(|ch| escape_char(u32::from(ch), "\"\\")).collect::<String>())
}

fn gbnf_name(rule: &str) -> String {
    rule.replace('_', "-")
}

fn gbnf_cls(ranges: &[(u32, u32)], negated: bool) -> String {
    // llama.cpp has no escape for `^`, so it is written by its number.
    let (not, body) = set_body(ranges, negated, "]\\-[");
    format!("[{}{}]", if not { "^" } else { "" }, body.replace('^', "\\x5E"))
}

fn lark_name(rule: &str) -> String {
    rule.replace('-', "_")
}

fn lark_cls(ranges: &[(u32, u32)], negated: bool) -> String {
    let (not, body) = set_body(ranges, negated, "]\\^-[/");
    format!("/[{}{body}]/", if not { "^" } else { "" })
}

/// GBNF, as llama.cpp reads it.
pub const GBNF: Form<'static> = Form { name: &gbnf_name, lit, cls: gbnf_cls };

/// Lark, its rules; a terminal is written by [`terminal_name`].
pub const LARK: Form<'static> = Form { name: &lark_name, lit, cls: lark_cls };

fn rules(core: &Core, entries: &[&str], form: &Form, operator: &str) -> Result<String, String> {
    let mut written: HashMap<String, String> = HashMap::new();
    let mut lines = Vec::new();
    for name in reached(core, entries) {
        let out = (form.name)(&name);
        if let Some(other) = written.get(&out)
            && *other != name
        {
            return Err(format!("{name} and {other} are both written {out}"));
        }
        written.insert(out.clone(), name.clone());
        let Some(body) = plain(&core.rules[&name]) else {
            let form = if operator == "::=" { "GBNF" } else { "Lark" };
            return Err(format!("{name} takes only the empty text, which {form} does not write as a rule"));
        };
        if let Some(about) = core.about.get(&name)
            && *about != name
        {
            lines.push(format!("# {about}"));
        }
        lines.push(format!("{out} {operator} {}", write(&body, form, Inside::Top)));
    }
    Ok(lines.join("\n"))
}

/// The GBNF of one kind of file: `root` is its rule.
///
/// # Errors
/// When a rule takes only the empty text, or two are written alike.
pub fn to_gbnf(core: &Core, entry: &str) -> Result<String, String> {
    let kind = match entry {
        "module" => ".sky file",
        "view" => ".skyview file",
        _ => "file of an icons folder",
    };
    Ok(format!(
        "{}\n\nroot ::= {}\n\n{}\n",
        head(&format!("GBNF, for llama.cpp, of a {kind}")),
        gbnf_name(entry),
        rules(core, &[entry], &GBNF, "::=")?
    ))
}

/// The Lark of the three kinds of file: `module`, `view`, and `icon` are its start symbols, read with Earley and the
/// dynamic lexer. A rule of characters that names no rule of the language is a terminal of Lark, one pattern that
/// takes what its automaton takes, the longest it can, as the space around it in the grammar makes sure is meant; the
/// others are rules, of characters where the grammar writes them so. Lark writes out each choice of a rule, and the
/// choices and the parts that may be left out in a row multiply: each of them is a rule of its own, named with `_`,
/// which Lark leaves out of the trees it makes, and one for each that is written alike.
///
/// # Errors
/// When a rule takes only the empty text.
pub fn to_lark(core: &Core) -> Result<String, String> {
    let terminals = lark_terminals(core);
    let note = "#\n# Lark(text, start=[\"module\", \"view\", \"icon\"], parser=\"earley\", lexer=\"dynamic\", ambiguity=\"forest\")";
    let name = |rule: &str| if terminals.contains_key(rule) { terminal_name(rule) } else { lark_name(rule) };
    let form = Form { name: &name, ..LARK };
    let mut lines = Vec::new();
    let mut parts: HashMap<String, String> = HashMap::new();
    let entries: Vec<&str> = core.entries.iter().map(String::as_str).collect();
    let reached = reached_rules(core, &entries, &terminals);
    for rule in &reached {
        let Some(body) = plain(&core.rules[rule]) else {
            return Err(format!("{rule} takes only the empty text, which Lark does not write as a rule"));
        };
        if let Some(about) = core.about.get(rule)
            && about != rule
        {
            lines.push(format!("# {about}"));
        }
        let mut own: Vec<String> = Vec::new();
        let top = apart(&body, &mut |node| part(node, rule, &form, &mut parts, &mut own));
        lines.push(format!("{}: {}", (form.name)(rule), write(&top, &form, Inside::Top)));
        lines.extend(own);
    }
    let mut used = Vec::new();
    for rule in &reached {
        visit_refs(&core.rules[rule], &mut |reference| {
            if terminals.contains_key(reference) && !used.contains(&reference.to_string()) {
                used.push(reference.to_string());
            }
        });
    }
    used.sort();
    for rule in used {
        lines.push(format!("{}: /{}/", terminal_name(&rule), terminals[&rule]));
    }
    Ok(format!("{}\n{note}\n\n{}\n", head("Lark"), lines.join("\n")))
}

// A part of a row of a rule, written as a rule of its own, once for each that is written alike.
fn part(node: &Node, rule: &str, form: &Form, parts: &mut HashMap<String, String>, own: &mut Vec<String>) -> Node {
    let inner = apart(node, &mut |inner| part(inner, rule, form, parts, own));
    let written = write(&inner, form, Inside::Top);
    if !parts.contains_key(&written) {
        let name = format!("_{}_{}", lark_name(rule), own.len() + 1);
        own.push(format!("{name}: {written}"));
        parts.insert(written.clone(), name);
    }
    Node::Ref(parts[&written].clone())
}

// A body whose rows hold no choice and no part that may be left out: `part` names a rule of its own for each.
fn apart(node: &Node, part: &mut dyn FnMut(&Node) -> Node) -> Node {
    let row = |item: &Node, part: &mut dyn FnMut(&Node) -> Node| match item {
        Node::Alt(_) | Node::Rep { op: Op::Maybe | Op::Any, .. } => part(item),
        _ => apart(item, part),
    };
    match node {
        Node::Seq(items) => Node::Seq(items.iter().map(|item| row(item, part)).collect()),
        Node::Alt(items) => Node::Alt(items.iter().map(|item| apart(item, part)).collect()),
        Node::Rep { op, item } => Node::Rep { op: *op, item: Box::new(apart(item, part)) },
        other => other.clone(),
    }
}

/// The name of a terminal of Lark.
#[must_use]
pub fn terminal_name(rule: &str) -> String {
    rule.replace('-', "_").to_uppercase()
}

/// The rules of characters that are Lark's terminals, each with its pattern: those whose automaton takes no empty
/// text and goes back only to where it is.
#[must_use]
pub fn lark_terminals(core: &Core) -> IndexMap<String, String> {
    let mut out = IndexMap::new();
    for name in &core.lexical {
        if core.states.contains_key(name) && !core.rules.contains_key(name) {
            continue;
        }
        let Some(dfa) = automaton_of(core, name) else { continue };
        if dfa.accepting[dfa.start] {
            continue;
        }
        if let Some(pattern) = pattern_of(&dfa) {
            out.insert(name.clone(), pattern);
        }
    }
    out
}

/// Each rule a part names, as it comes.
pub fn visit_refs(node: &Node, visit: &mut dyn FnMut(&str)) {
    match node {
        Node::Ref(name) => visit(name),
        Node::Seq(items) | Node::Alt(items) => {
            for item in items {
                visit_refs(item, visit);
            }
        }
        Node::Rep { item, .. } => visit_refs(item, visit),
        _ => {}
    }
}

// The rules reached from the entries, not into a terminal.
fn reached_rules(core: &Core, entries: &[&str], terminals: &IndexMap<String, String>) -> Vec<String> {
    fn visit(
        core: &Core,
        name: &str,
        terminals: &IndexMap<String, String>,
        seen: &mut HashSet<String>,
        out: &mut Vec<String>,
    ) {
        if seen.contains(name) || terminals.contains_key(name) {
            return;
        }
        seen.insert(name.to_string());
        out.push(name.to_string());
        let mut named = Vec::new();
        visit_refs(&core.rules[name], &mut |reference| named.push(reference.to_string()));
        for reference in named {
            visit(core, &reference, terminals, seen, out);
        }
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for entry in entries {
        visit(core, entry, terminals, &mut seen, &mut out);
    }
    out
}

fn pattern_set(ranges: &Ranges) -> String {
    let (negated, body) = set_body(ranges, false, "]\\^-[/");
    format!("[{}{body}]", if negated { "^" } else { "" })
}

/// A pattern of Python that takes what an automaton takes, the longest it can. Each state is its loops, then one of
/// its moves, or the end where it may end; the moves of a state take sets that do not meet, so the pattern is read as
/// the automaton is, one way. A loop through other states goes round one of them, its hub, the only one of the loop
/// that may end or leave it: the others only go on round it, back to the hub. None for an automaton of another shape.
#[must_use]
pub fn pattern_of(dfa: &Dfa) -> Option<String> {
    let component = strong_components(dfa);
    // The hub of each loop through more than one state: its one state that may end, or leave it.
    let mut members: IndexMap<usize, Vec<usize>> = IndexMap::new();
    for (state, &c) in component.iter().enumerate() {
        members.entry(c).or_default().push(state);
    }
    let mut hubs: HashMap<usize, usize> = HashMap::new();
    for (&c, states) in &members {
        if states.len() < 2 {
            continue;
        }
        let ways: Vec<usize> = states
            .iter()
            .copied()
            .filter(|&state| dfa.accepting[state] || dfa.moves[state].iter().any(|(_, to)| component[*to] != c))
            .collect();
        if ways.len() != 1 {
            return None;
        }
        hubs.insert(c, ways[0]);
    }
    let mut patterns = Patterns { dfa, component, hubs, made: HashMap::new() };
    patterns.of(dfa.start)
}

struct Patterns<'a> {
    dfa: &'a Dfa,
    component: Vec<usize>,
    hubs: HashMap<usize, usize>,
    made: HashMap<usize, Option<String>>,
}

impl Patterns<'_> {
    fn ends(&self, state: usize) -> bool {
        self.dfa.accepting[state] && self.dfa.moves[state].is_empty()
    }

    // The way back to `hub` from a state inside its loop, which neither ends nor leaves the loop.
    fn back(&self, state: usize, hub: usize, seen: &HashSet<usize>) -> Option<String> {
        if seen.contains(&state) || self.dfa.accepting[state] {
            return None;
        }
        let mut parts = Vec::new();
        let mut looped = String::new();
        for (ranges, to) in &self.dfa.moves[state] {
            if *to == state {
                looped = format!("{}*", pattern_set(ranges));
            } else if *to == hub {
                parts.push(pattern_set(ranges));
            } else if self.component[*to] == self.component[hub] {
                let mut deeper = seen.clone();
                deeper.insert(state);
                let rest = self.back(*to, hub, &deeper)?;
                parts.push(format!("{}{rest}", pattern_set(ranges)));
            } else {
                return None;
            }
        }
        if parts.is_empty() {
            return None;
        }
        let way = if parts.len() == 1 { parts.pop().expect("one") } else { format!("(?:{})", parts.join("|")) };
        Some(format!("{looped}{way}"))
    }

    fn of(&mut self, state: usize) -> Option<String> {
        if let Some(made) = self.made.get(&state) {
            return made.clone();
        }
        self.made.insert(state, None);
        // A state of a loop that is not its hub goes round to the hub, and on from there.
        if let Some(&hub) = self.hubs.get(&self.component[state])
            && hub != state
        {
            let round = self.back(state, hub, &HashSet::new());
            let on = if round.is_some() { self.of(hub) } else { None };
            let pattern = round.zip(on).map(|(round, on)| format!("{round}{on}"));
            self.made.insert(state, pattern.clone());
            return pattern;
        }
        let mut loops: Vec<String> = Vec::new();
        let mut parts: Vec<String> = Vec::new();
        for (ranges, to) in &self.dfa.moves[state] {
            if *to == state {
                loops.push(pattern_set(ranges));
            } else if self.component[*to] == self.component[state] {
                let rest = self.back(*to, state, &HashSet::from([state]))?;
                loops.push(format!("{}{rest}", pattern_set(ranges)));
            } else {
                let rest = if self.ends(*to) { String::new() } else { self.of(*to)? };
                parts.push(format!("{}{rest}", pattern_set(ranges)));
            }
        }
        let accepting = self.dfa.accepting[state];
        let looped = match loops.len() {
            0 => String::new(),
            1 if !loops[0][1..].contains('[') => format!("{}*", loops[0]),
            _ => format!("(?:{})*", loops.join("|")),
        };
        let after = match parts.len() {
            0 => String::new(),
            1 if !accepting => parts.pop().expect("one"),
            _ => format!("(?:{}){}", parts.join("|"), if accepting { "?" } else { "" }),
        };
        let pattern = format!("{looped}{after}");
        self.made.insert(state, Some(pattern.clone()));
        Some(pattern)
    }
}

// The strongly connected parts of an automaton, as the number of each state's part (Tarjan).
fn strong_components(dfa: &Dfa) -> Vec<usize> {
    struct Tarjan<'a> {
        dfa: &'a Dfa,
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on_stack: Vec<bool>,
        part: Vec<usize>,
        stack: Vec<usize>,
        next: usize,
        parts: usize,
    }
    impl Tarjan<'_> {
        fn visit(&mut self, v: usize) {
            self.index[v] = Some(self.next);
            self.low[v] = self.next;
            self.next += 1;
            self.stack.push(v);
            self.on_stack[v] = true;
            for (_, w) in &self.dfa.moves[v] {
                let w = *w;
                match self.index[w] {
                    None => {
                        self.visit(w);
                        self.low[v] = self.low[v].min(self.low[w]);
                    }
                    Some(index) if self.on_stack[w] => self.low[v] = self.low[v].min(index),
                    Some(_) => {}
                }
            }
            if Some(self.low[v]) == self.index[v] {
                loop {
                    let w = self.stack.pop().expect("a state");
                    self.on_stack[w] = false;
                    self.part[w] = self.parts;
                    if w == v {
                        break;
                    }
                }
                self.parts += 1;
            }
        }
    }
    let n = dfa.accepting.len();
    let mut tarjan = Tarjan {
        dfa,
        index: vec![None; n],
        low: vec![0; n],
        on_stack: vec![false; n],
        part: vec![0; n],
        stack: Vec::new(),
        next: 0,
        parts: 0,
    };
    for v in 0..n {
        if tarjan.index[v].is_none() {
            tarjan.visit(v);
        }
    }
    tarjan.part
}
