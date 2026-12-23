//! The grammar made plain from what docs/spec/grammar.md writes: every rule that takes rules made once for each set
//! of rules it is given, the space between the parts of a rule of the language written where it goes, and each
//! `word - keyword` made into the rules of the characters it takes. The published grammars, the recognizer, and the
//! sampler all read this one.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use indexmap::{IndexMap, IndexSet};

use crate::read::{Mark, Op, Ranges, Written, WrittenRule, read_grammar};

/// A part of a rule of the grammar made plain.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Node {
    /// A text.
    Lit(String),
    /// A set of characters, or every character but those of the set.
    Class {
        /// Its ranges.
        ranges: Ranges,
        /// Whether it is every character but those.
        negated: bool,
    },
    /// A rule.
    Ref(String),
    /// Parts one after another.
    Seq(Vec<Node>),
    /// Choices.
    Alt(Vec<Node>),
    /// A part with how often it comes.
    Rep {
        /// How often.
        op: Op,
        /// The part.
        item: Box<Node>,
    },
    /// The empty text.
    Empty,
}

/// An automaton of characters: each state's moves, each on a set of characters that no other of its moves meets.
#[derive(Clone, Debug)]
pub struct Dfa {
    /// The state it starts in.
    pub start: usize,
    /// Whether each state ends a text it takes.
    pub accepting: Vec<bool>,
    /// The moves of each state: the characters, and the state they lead to.
    pub moves: Vec<Vec<(Ranges, usize)>>,
}

/// The grammar made plain. `about` says what each rule is, as the specification writes it, for the comments of the
/// published grammars. `lexical` names the rules of characters, `:=` and the rules of each word without texts;
/// `states` each rule that is a state of such a word's automaton, with it, so that a published form can write a word
/// as one pattern.
#[derive(Debug)]
pub struct Core {
    /// The rules, in the order they were made.
    pub rules: IndexMap<String, Node>,
    /// What each rule is, as the specification writes it.
    pub about: IndexMap<String, String>,
    /// The rules a file is read from.
    pub entries: Vec<String>,
    /// The rules of characters.
    pub lexical: IndexSet<String>,
    /// Each rule that is a state of a word's automaton, with it.
    pub states: IndexMap<String, (Arc<Dfa>, usize)>,
}

/// The rules a file is read from: a module, a view, an icon.
pub const ENTRIES: [&str; 3] = ["module", "view", "icon"];

/// The last code point.
pub const MAX_CODE_POINT: u32 = 0x10_FFFF;

// What the space between two parts is made of, by its mark, and in `inline(...)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Gap {
    Space,
    Line,
    NewLine,
}

impl Gap {
    // The rule of the space: outside `inline(...)`, inside it, and after a `/`, where the space starts with a blank,
    // so that a comment is not read with it.
    fn rule(self, inline: bool, slash: bool) -> &'static str {
        match (self, inline, slash) {
            (Gap::Space, true, _) => "inline_space",
            (Gap::Space, false, true) => "space_after_slash",
            (Gap::Space, false, false) => "space",
            (Gap::Line, ..) => "line_space",
            (Gap::NewLine, true, _) => "inline_new_line",
            (Gap::NewLine, false, true) => "new_line_after_slash",
            (Gap::NewLine, false, false) => "new_line",
        }
    }

    fn of(mark: Option<Mark>) -> Gap {
        match mark {
            Some(Mark::Line) => Gap::Line,
            Some(Mark::Later) => Gap::NewLine,
            None => Gap::Space,
        }
    }
}

// The characters, and the pairs of them, that are read as one when nothing comes between them: two characters of
// words, and the first and second characters of `<-`, `->`, `==`, `!=`, `<=`, `>=`, and `//`.
const WORD: u32 = 1;
const MARKS: [char; 6] = ['<', '-', '>', '=', '!', '/'];
const JOINS: [(char, char); 7] = [('<', '-'), ('-', '>'), ('=', '='), ('!', '='), ('<', '='), ('>', '='), ('/', '/')];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Arg {
    Nothing,
    Rule { name: String, args: Vec<Arg> },
}

// A part while the grammar is made: the space between parts is said once what is around it is known, and a word
// without texts once every rule is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Work {
    Lit(String),
    Class { ranges: Ranges, negated: bool },
    Ref(String),
    Seq(Vec<Work>),
    // A choice of a rule whose choices start with marks of their own, `~ currency`, keeps the mark of each.
    Alt { items: Vec<Work>, marks: Option<Vec<Option<Mark>>> },
    Rep { op: Op, item: Box<Work> },
    Empty,
    Gap { kind: Gap, inline: bool, prev: Vec<Work>, next: Vec<Work> },
    Diff { base: Box<Work>, minus: Box<Work> },
}

impl Work {
    fn alt(items: Vec<Work>) -> Work {
        Work::Alt { items, marks: None }
    }

    fn of(node: &Node) -> Work {
        match node {
            Node::Lit(s) => Work::Lit(s.clone()),
            Node::Class { ranges, negated } => Work::Class { ranges: ranges.clone(), negated: *negated },
            Node::Ref(name) => Work::Ref(name.clone()),
            Node::Seq(items) => Work::Seq(items.iter().map(Work::of).collect()),
            Node::Alt(items) => Work::alt(items.iter().map(Work::of).collect()),
            Node::Rep { op, item } => Work::Rep { op: *op, item: Box::new(Work::of(item)) },
            Node::Empty => Work::Empty,
        }
    }
}

// A part of a sequence of a rule of the language: the mark before it, how often it comes, and its choices with their
// own marks, when they have them.
#[derive(Clone, Debug)]
struct Placed {
    mark: Option<Mark>,
    op: Option<Op>,
    node: Work,
    alts: Option<Vec<(Option<Mark>, Work)>>,
}

// The choices of a part, each with the mark it starts with.
type Choices = (Vec<Work>, Vec<Option<Mark>>);

struct Pending {
    name: String,
    rule: String,
    args: Vec<Arg>,
    inline: bool,
}

/// The grammar of a specification, made plain.
///
/// # Errors
/// What of the notation or of the grammar a rule breaks.
pub fn build_core(markdown: &str) -> Result<Core, String> {
    let written = read_grammar(markdown)?;
    Builder {
        written,
        instances: HashMap::new(),
        work: IndexMap::new(),
        about: IndexMap::new(),
        taken: HashSet::new(),
        written_of: HashMap::new(),
        pending: VecDeque::new(),
        anchors: Vec::new(),
    }
    .build()
}

struct Builder {
    written: IndexMap<String, WrittenRule>,
    instances: HashMap<String, String>,
    work: IndexMap<String, Work>,
    about: IndexMap<String, String>,
    taken: HashSet<String>,
    written_of: HashMap<String, String>,
    pending: VecDeque<Pending>,
    // The parts of a rule of the language that must not be nothing, checked once what may be nothing is known.
    anchors: Vec<(Work, String)>,
}

type Env = HashMap<String, Arg>;

impl Builder {
    fn build(mut self) -> Result<Core, String> {
        for entry in ENTRIES {
            self.instance(entry, &[], false)?;
        }
        for gap in [Gap::Space, Gap::Line, Gap::NewLine] {
            for (inline, slash) in [(false, false), (true, false), (false, true)] {
                self.instance(gap.rule(inline, slash), &[], false)?;
            }
        }
        while let Some(next) = self.pending.pop_front() {
            let rule = self.written[&next.rule].clone();
            let env: Env = rule.params.iter().cloned().zip(next.args.iter().cloned()).collect();
            let body = self.lower(&rule.body, &env, next.inline && !rule.exact, rule.exact, &next.name)?;
            let Some(body) = body else { return Err(format!("{} is nothing in every choice", next.name)) };
            self.work.insert(next.name, body);
        }
        let mut sets = Sets::new(&self.work);
        for (node, rule) in &self.anchors {
            if sets.nullable(node) {
                return Err(format!("{rule}: a part that may be nothing is written without ? or *"));
            }
        }
        let mut rules = IndexMap::new();
        let mut diffs = Diffs::default();
        // The rules of space made while finishing are finished too, after the others, as they are made.
        let mut at = 0;
        while at < self.work.len() {
            let (name, node) = self.work.get_index(at).map(|(n, w)| (n.clone(), w.clone())).expect("a rule");
            at += 1;
            // A rule that is a word without texts is the first rule of its automaton.
            if let Work::Diff { .. } = node {
                diffs.made.push((name, node));
            } else {
                let rule = self.written_of[&name].clone();
                let finished = self.finish(&node, &mut sets, &mut diffs, &rule, &HashSet::new())?;
                rules.insert(name, finished);
            }
        }
        let states = diffs.expand(&mut rules, &self.work)?;
        let mut lexical: IndexSet<String> =
            self.work.keys().filter(|name| self.written[&self.written_of[*name]].exact).cloned().collect();
        lexical.extend(states.keys().cloned());
        Ok(Core { rules, about: self.about, entries: ENTRIES.map(String::from).to_vec(), lexical, states })
    }

    // The name of a rule made for these rules, made the first time it is asked for.
    fn instance(&mut self, name: &str, args: &[Arg], inline: bool) -> Result<String, String> {
        let Some(rule) = self.written.get(name) else { return Err(format!("no rule {name}")) };
        if rule.params.len() != args.len() {
            return Err(format!("{name} takes {} rules, given {}", rule.params.len(), args.len()));
        }
        let keep_inline = inline && !rule.exact;
        let key = format!(
            "{name}({}){}",
            args.iter().map(render).collect::<Vec<_>>().join(","),
            if keep_inline { "!" } else { "" }
        );
        if let Some(known) = self.instances.get(&key) {
            return Ok(known.clone());
        }
        let mut parts = vec![name.to_string()];
        parts.extend(args.iter().map(|arg| match arg {
            Arg::Nothing => "nothing".to_string(),
            Arg::Rule { name, .. } => name.clone(),
        }));
        if keep_inline {
            parts.push("inline".to_string());
        }
        let mut made = parts.join("-");
        if self.taken.contains(&made) {
            let mut n = 2;
            while self.taken.contains(&format!("{made}-{n}")) {
                n += 1;
            }
            made = format!("{made}-{n}");
        }
        self.taken.insert(made.clone());
        self.written_of.insert(made.clone(), name.to_string());
        self.instances.insert(key, made.clone());
        let about = if args.is_empty() {
            name.to_string()
        } else {
            format!("{name}({})", args.iter().map(render).collect::<Vec<_>>().join(", "))
        };
        self.about.insert(made.clone(), format!("{about}{}", if keep_inline { ", inline" } else { "" }));
        self.pending.push_back(Pending {
            name: made.clone(),
            rule: name.to_string(),
            args: args.to_vec(),
            inline: keep_inline,
        });
        Ok(made)
    }

    fn resolve(w: &Written, env: &Env) -> Result<Arg, String> {
        match w {
            Written::Nothing => Ok(Arg::Nothing),
            Written::Ref { name, args } => {
                if let Some(bound) = env.get(name) {
                    if args.is_empty() {
                        return Ok(bound.clone());
                    }
                    let Arg::Rule { name: bound, args: given } = bound else { return Ok(Arg::Nothing) };
                    if !given.is_empty() {
                        return Err(format!("{name} is given its rules already"));
                    }
                    let args = args.iter().map(|arg| Builder::resolve(arg, env)).collect::<Result<_, _>>()?;
                    return Ok(Arg::Rule { name: bound.clone(), args });
                }
                let args = args.iter().map(|arg| Builder::resolve(arg, env)).collect::<Result<_, _>>()?;
                Ok(Arg::Rule { name: name.clone(), args })
            }
            other => Err(format!("a rule is given only rules, and NOTHING: {other:?}")),
        }
    }

    // A part lowered; `None` is NOTHING.
    fn lower(&mut self, w: &Written, env: &Env, inline: bool, exact: bool, rule: &str) -> Result<Option<Work>, String> {
        Ok(match w {
            Written::Lit { s, prefix } => {
                if *prefix {
                    return Err(format!("{rule}: \"{s}\"... is written only after -"));
                }
                Some(if s.is_empty() { Work::Empty } else { Work::Lit(s.clone()) })
            }
            Written::Class { ranges, negated } => Some(Work::Class { ranges: ranges.clone(), negated: *negated }),
            Written::Nothing => None,
            Written::Ref { .. } => match Builder::resolve(w, env)? {
                Arg::Nothing => None,
                Arg::Rule { name, args } => Some(Work::Ref(self.instance(&name, &args, inline)?)),
            },
            Written::Inline(of) => self.lower(of, env, true, exact, rule)?,
            Written::Diff { base, minus } => {
                let Some(base) = self.lower(base, env, inline, true, rule)? else { return Ok(None) };
                let minus = self.minus(minus, env, rule)?;
                Some(Work::Diff { base: Box::new(base), minus: Box::new(minus) })
            }
            Written::Alt(choices) => {
                let mut items = Vec::new();
                let mut marks = Vec::new();
                for item in choices {
                    let Some(lowered) = self.lower(item, env, inline, exact, rule)? else { continue };
                    items.push(lowered);
                    marks.push(if exact { None } else { lead_mark(item) });
                }
                if items.is_empty() {
                    return Ok(None);
                }
                if items.len() == 1 {
                    if marks[0].is_some() {
                        return Err(format!("{rule}: a mark starts the one choice left of a choice"));
                    }
                    return Ok(items.pop());
                }
                let marked = marks.iter().any(Option::is_some);
                Some(Work::Alt { items, marks: marked.then_some(marks) })
            }
            Written::Rep { op, item } => match self.lower(item, env, inline, exact, rule)? {
                None => (*op != Op::Many).then_some(Work::Empty),
                Some(item) => Some(Work::Rep { op: *op, item: Box::new(item) }),
            },
            Written::Gap { item, .. } => {
                if exact {
                    return Err(format!("{rule}: ~ and / are written in a rule of the language"));
                }
                self.lower(item, env, inline, exact, rule)?
            }
            Written::Seq(items) => {
                if exact {
                    self.exact_seq(items, env, inline, rule)?
                } else {
                    self.spaced_seq(items, env, inline, rule)?
                }
            }
        })
    }

    // What `-` takes away: a rule of characters, a text, or every text that starts with one, `"on"...`.
    fn minus(&mut self, w: &Written, env: &Env, rule: &str) -> Result<Work, String> {
        match w {
            Written::Lit { s, prefix: true } => Ok(Work::Seq(vec![
                Work::Lit(s.clone()),
                Work::Rep { op: Op::Any, item: Box::new(Work::Class { ranges: Vec::new(), negated: true }) },
            ])),
            Written::Alt(items) => {
                Ok(Work::alt(items.iter().map(|item| self.minus(item, env, rule)).collect::<Result<_, _>>()?))
            }
            _ => self.lower(w, env, false, true, rule)?.ok_or_else(|| format!("{rule}: - takes away nothing")),
        }
    }

    fn exact_seq(&mut self, items: &[Written], env: &Env, inline: bool, rule: &str) -> Result<Option<Work>, String> {
        let mut out = Vec::new();
        for item in items {
            let Some(lowered) = self.lower(item, env, inline, true, rule)? else { return Ok(None) };
            if lowered != Work::Empty {
                out.push(lowered);
            }
        }
        Ok(Some(match out.len() {
            0 => Work::Empty,
            1 => out.pop().expect("one"),
            _ => Work::Seq(out),
        }))
    }

    // A sequence of a rule of the language, with the space between its parts. A part that may be left out takes the
    // space before it with it, or, before the first part that is always there, the space after it, so that two
    // spaces never stand side by side.
    fn spaced_seq(&mut self, items: &[Written], env: &Env, inline: bool, rule: &str) -> Result<Option<Work>, String> {
        let mut parts: Vec<Placed> = Vec::new();
        for raw in items {
            let mut w = raw;
            let mut mark = None;
            if let Written::Gap { mark: m, item } = w {
                mark = Some(*m);
                w = item;
            }
            let mut op = None;
            if let Written::Rep { op: o, item } = w {
                op = Some(*o);
                w = item;
            }
            let optional = matches!(op, Some(Op::Maybe | Op::Any));
            // A group whose choices start with their own marks takes the space into each choice.
            let mut alts = None;
            match w {
                Written::Alt(choices) if choices.iter().any(|item| lead_mark(item).is_some()) => {
                    let mut own = Vec::new();
                    for item in choices {
                        if let Some(lowered) = self.lower(item, env, inline, false, rule)? {
                            own.push((lead_mark(item), lowered));
                        }
                    }
                    if own.is_empty() {
                        if optional {
                            continue;
                        }
                        return Ok(None);
                    }
                    alts = Some(own);
                }
                _ => {
                    if mark.is_none() {
                        mark = lead_mark(w);
                    }
                }
            }
            let node = match &alts {
                Some(own) if own.len() == 1 => own[0].1.clone(),
                Some(own) => Work::alt(own.iter().map(|(_, node)| node.clone()).collect()),
                None => {
                    let Some(node) = self.lower(w, env, inline, false, rule)? else {
                        if optional {
                            continue;
                        }
                        return Ok(None);
                    };
                    node
                }
            };
            if node == Work::Empty {
                continue;
            }
            parts.push(Placed { mark, op, node, alts });
        }
        if parts.is_empty() {
            return Ok(Some(Work::Empty));
        }
        Ok(Some(self.placed(&parts, inline, rule)))
    }

    // The parts of a sequence with the space between them. A part that may be left out at the start is two choices,
    // with it and without it, so that the space after it is said for what follows it in each; any other that may be
    // left out takes the space before it with it.
    fn placed(&mut self, parts: &[Placed], inline: bool, rule: &str) -> Work {
        let optional = |part: &Placed| matches!(part.op, Some(Op::Maybe | Op::Any));
        if optional(&parts[0]) {
            let head = &parts[0];
            let rest = &parts[1..];
            let mut with =
                vec![Placed { op: if head.op == Some(Op::Maybe) { None } else { Some(Op::Many) }, ..head.clone() }];
            with.extend(rest.iter().cloned());
            let with = self.placed(&with, inline, rule);
            if rest.is_empty() {
                return Work::Rep { op: head.op.expect("an op"), item: Box::new(with) };
            }
            let without = self.placed(rest, inline, rule);
            return Work::alt(vec![with, without]);
        }
        let gap = |mark: Option<Mark>, prev: Vec<Work>, next: Vec<Work>| Work::Gap {
            kind: Gap::of(mark),
            inline,
            prev,
            next,
        };
        // The space, then the part: into each of its choices when they have marks of their own.
        let spaced = |part: &Placed, prev: &[Work], own: bool| -> Work {
            let mut before = prev.to_vec();
            if own {
                before.push(part.node.clone());
            }
            match &part.alts {
                Some(alts) if alts.len() > 1 => Work::alt(
                    alts.iter()
                        .map(|(mark, node)| {
                            Work::Seq(vec![gap(mark.or(part.mark), before.clone(), vec![node.clone()]), node.clone()])
                        })
                        .collect(),
                ),
                alts => {
                    let mark = alts.as_ref().and_then(|alts| alts.first()).and_then(|(mark, _)| *mark).or(part.mark);
                    Work::Seq(vec![gap(mark, before, vec![part.node.clone()]), part.node.clone()])
                }
            }
        };
        let mut out = Vec::new();
        let anchor = &parts[0];
        self.anchors.push((anchor.node.clone(), rule.to_string()));
        out.push(anchor.node.clone());
        if anchor.op == Some(Op::Many) {
            out.push(Work::Rep {
                op: Op::Any,
                item: Box::new(spaced(anchor, std::slice::from_ref(&anchor.node), false)),
            });
        }
        for i in 1..parts.len() {
            let part = &parts[i];
            let mut prev = Vec::new();
            for j in (0..i).rev() {
                prev.push(parts[j].node.clone());
                if !optional(&parts[j]) {
                    break;
                }
            }
            match part.op {
                None => {
                    self.anchors.push((part.node.clone(), rule.to_string()));
                    out.push(spaced(part, &prev, false));
                }
                Some(Op::Maybe) => out.push(Work::Rep { op: Op::Maybe, item: Box::new(spaced(part, &prev, false)) }),
                Some(Op::Any) => out.push(Work::Rep { op: Op::Any, item: Box::new(spaced(part, &prev, true)) }),
                Some(Op::Many) => {
                    self.anchors.push((part.node.clone(), rule.to_string()));
                    out.push(spaced(part, &prev, false));
                    out.push(Work::Rep {
                        op: Op::Any,
                        item: Box::new(spaced(part, std::slice::from_ref(&part.node), false)),
                    });
                }
            }
        }
        let mut flat: Vec<Work> = out
            .into_iter()
            .flat_map(|node| match node {
                Work::Seq(items) => items,
                other => vec![other],
            })
            .collect();
        if flat.len() == 1 { flat.pop().expect("one") } else { Work::Seq(flat) }
    }

    // The choices of a part that is a choice, or that names a rule of the language that is one.
    fn choices(&self, node: &Work, inside: &HashSet<String>) -> Result<Option<Choices>, String> {
        let of = |items: &Vec<Work>, marks: &Option<Vec<Option<Mark>>>| {
            (items.clone(), marks.clone().unwrap_or_else(|| vec![None; items.len()]))
        };
        match node {
            Work::Alt { items, marks } => Ok(Some(of(items, marks))),
            Work::Ref(name) => {
                let Some(Work::Alt { items, marks }) = self.work.get(name) else { return Ok(None) };
                if self.written[&self.written_of[name]].exact {
                    return Ok(None);
                }
                if inside.contains(name) {
                    if marks.is_some() {
                        return Err(format!(
                            "{name}: its choices start with marks, and it is named inside one of them"
                        ));
                    }
                    return Ok(None);
                }
                Ok(Some(of(items, marks)))
            }
            _ => Ok(None),
        }
    }

    // A part with the space resolved: what may not be nothing, `space`, else what may be. `inside` names the rules
    // whose choices are set here, inside which their own are not set again.
    fn finish(
        &mut self,
        node: &Work,
        sets: &mut Sets,
        diffs: &mut Diffs,
        rule: &str,
        inside: &HashSet<String>,
    ) -> Result<Node, String> {
        match node {
            Work::Gap { kind, inline, prev, next } => {
                let last = prev.iter().fold(0, |acc, prev| acc | sets.last(prev));
                let name = self.instance(kind.rule(*inline, last & bit('/') != 0), &[], false)?;
                // The rules of space are made now: they are of characters, and hold no space of their own.
                while let Some(next) = self.pending.pop_front() {
                    let body = self.written[&next.rule].body.clone();
                    let Some(body) = self.lower(&body, &Env::new(), false, true, &next.name)? else {
                        return Err(format!("{} is nothing", next.name));
                    };
                    self.work.insert(next.name, body);
                    sets.fix(&self.work);
                }
                let reference = Node::Ref(name);
                if *kind == Gap::NewLine {
                    return Ok(reference);
                }
                let first = next.iter().fold(0, |acc, next| acc | sets.first(next));
                Ok(if joins(last, first) { reference } else { Node::Rep { op: Op::Maybe, item: Box::new(reference) } })
            }
            Work::Diff { .. } => Ok(Node::Ref(diffs.add(rule, node))),
            Work::Seq(work) => self.finish_seq(work, sets, diffs, rule, inside),
            Work::Alt { items, .. } => Ok(Node::Alt(
                items.iter().map(|item| self.finish(item, sets, diffs, rule, inside)).collect::<Result<_, _>>()?,
            )),
            Work::Rep { op, item } => {
                Ok(Node::Rep { op: *op, item: Box::new(self.finish(item, sets, diffs, rule, inside)?) })
            }
            Work::Ref(name) => {
                if let Some(Work::Alt { marks: Some(_), .. }) = self.work.get(name) {
                    return Err(format!("{rule}: {name} starts with a mark, and nothing is before it here"));
                }
                Ok(Node::Ref(name.clone()))
            }
            Work::Lit(s) => Ok(Node::Lit(s.clone())),
            Work::Class { ranges, negated } => Ok(Node::Class { ranges: ranges.clone(), negated: *negated }),
            Work::Empty => Ok(Node::Empty),
        }
    }

    // A sequence with the space between its parts resolved.
    fn finish_seq(
        &mut self,
        work: &[Work],
        sets: &mut Sets,
        diffs: &mut Diffs,
        rule: &str,
        inside: &HashSet<String>,
    ) -> Result<Node, String> {
        let mut items: Vec<Node> = Vec::new();
        // The space before each choice of the part just written, when it was said for each.
        let mut before_each: Option<Vec<Node>> = None;
        let mut i = 0;
        while i < work.len() {
            let gaps = before_each.take();
            let item = &work[i];
            let next = work.get(i + 1);
            if let Work::Gap { kind, prev, next: after, inline } = item
                && *kind != Gap::NewLine
            {
                // The space before a choice whose choices start some with a word and some without is said
                // for each: `else {` needs none, `else if` one.
                if let Some(next) = next
                    && let Some((choices, marks)) = self.choices(next, inside)?
                {
                    let last = prev.iter().fold(0, |acc, prev| acc | sets.last(prev));
                    let needs: Vec<bool> = choices.iter().map(|choice| joins(last, sets.first(choice))).collect();
                    let marked = marks.iter().any(Option::is_some);
                    if (needs.iter().any(|x| *x) && needs.iter().any(|x| !*x)) || marked {
                        let deeper = within(inside, next);
                        let (mut alts, mut spaces) = (Vec::new(), Vec::new());
                        for (choice, mark) in choices.iter().zip(&marks) {
                            let kind = match mark {
                                Some(Mark::Line) => Gap::Line,
                                Some(Mark::Later) => Gap::NewLine,
                                None => *kind,
                            };
                            let gap =
                                Work::Gap { kind, inline: *inline, prev: prev.clone(), next: vec![choice.clone()] };
                            let gap = self.finish(&gap, sets, diffs, rule, &deeper)?;
                            spaces.push(gap.clone());
                            alts.push(Node::Seq(vec![gap, self.finish(choice, sets, diffs, rule, &deeper)?]));
                        }
                        before_each = Some(spaces);
                        items.push(Node::Alt(alts));
                        i += 2;
                        continue;
                    }
                }
                // And the space after a choice whose choices end some with a mark and some without: `<`
                // before `-1`.
                if i > 0
                    && prev.len() == 1
                    && prev[0] == work[i - 1]
                    && let Some((choices, _)) = self.choices(&work[i - 1], inside)?
                {
                    let first = after.iter().fold(0, |acc, next| acc | sets.first(next));
                    let needs: Vec<bool> = choices.iter().map(|choice| joins(sets.last(choice), first)).collect();
                    if needs.iter().any(|x| *x) && needs.iter().any(|x| !*x) {
                        items.pop();
                        let deeper = within(inside, &work[i - 1]);
                        let mut alts = Vec::new();
                        for (at, choice) in choices.iter().enumerate() {
                            let gap = Work::Gap {
                                kind: *kind,
                                inline: *inline,
                                prev: vec![choice.clone()],
                                next: after.clone(),
                            };
                            let before = self.finish(choice, sets, diffs, rule, &deeper)?;
                            let after = self.finish(&gap, sets, diffs, rule, &deeper)?;
                            // The space before the choice, when it was said for each, is said with it.
                            let space = gaps.as_ref().map(|gaps| gaps[at].clone());
                            alts.push(Node::Seq(space.into_iter().chain([before, after]).collect()));
                        }
                        items.push(Node::Alt(alts));
                        i += 1;
                        continue;
                    }
                }
            }
            items.push(self.finish(item, sets, diffs, rule, inside)?);
            i += 1;
        }
        Ok(if items.len() == 1 { items.pop().expect("one") } else { Node::Seq(items) })
    }
}

fn within(inside: &HashSet<String>, node: &Work) -> HashSet<String> {
    let mut out = inside.clone();
    if let Work::Ref(name) = node {
        out.insert(name.clone());
    }
    out
}

fn lead_mark(w: &Written) -> Option<Mark> {
    match w {
        Written::Gap { mark, .. } => Some(*mark),
        Written::Seq(items) => lead_mark(&items[0]),
        _ => None,
    }
}

fn render(arg: &Arg) -> String {
    match arg {
        Arg::Nothing => "NOTHING".to_string(),
        Arg::Rule { name, args } if args.is_empty() => name.clone(),
        Arg::Rule { name, args } => format!("{name}({})", args.iter().map(render).collect::<Vec<_>>().join(", ")),
    }
}

fn joins(last: u32, first: u32) -> bool {
    if last & first & WORD != 0 {
        return true;
    }
    JOINS.iter().any(|&(a, b)| last & bit(a) != 0 && first & bit(b) != 0)
}

fn bit(ch: char) -> u32 {
    2 << MARKS.iter().position(|&mark| mark == ch).expect("a mark")
}

// The features of the characters of a set that the space cares for: whether one is of a word, and which of the
// marks are in it.
const WORD_RANGES: [(u32, u32); 4] = [(48, 57), (65, 90), (95, 95), (97, 122)];

fn features(ranges: &[(u32, u32)], negated: bool) -> u32 {
    let set = effective(ranges, negated);
    let mut out = 0;
    if set.iter().any(|&(a, b)| WORD_RANGES.iter().any(|&(c, d)| a <= d && c <= b)) {
        out |= WORD;
    }
    for mark in MARKS {
        let cp = u32::from(mark);
        if set.iter().any(|&(a, b)| a <= cp && cp <= b) {
            out |= bit(mark);
        }
    }
    out
}

fn char_features(ch: char) -> u32 {
    let cp = u32::from(ch);
    features(&[(cp, cp)], false)
}

// What may be nothing, and the features of the first and last characters, of every part, worked out together.
struct Sets {
    null: HashMap<String, bool>,
    firsts: HashMap<String, u32>,
    lasts: HashMap<String, u32>,
}

impl Sets {
    fn new(rules: &IndexMap<String, Work>) -> Sets {
        let mut sets = Sets { null: HashMap::new(), firsts: HashMap::new(), lasts: HashMap::new() };
        sets.fix(rules);
        sets
    }

    fn fix(&mut self, rules: &IndexMap<String, Work>) {
        loop {
            let mut changed = false;
            for (name, node) in rules {
                let n = self.nullable(node);
                let f = self.first(node);
                let l = self.last(node);
                if self.null.get(name) != Some(&n)
                    || self.firsts.get(name) != Some(&f)
                    || self.lasts.get(name) != Some(&l)
                {
                    self.null.insert(name.clone(), n);
                    self.firsts.insert(name.clone(), f);
                    self.lasts.insert(name.clone(), l);
                    changed = true;
                }
            }
            if !changed {
                return;
            }
        }
    }

    fn nullable(&self, node: &Work) -> bool {
        match node {
            Work::Lit(_) | Work::Class { .. } => false,
            Work::Empty | Work::Gap { .. } => true,
            Work::Ref(name) => self.null.get(name).copied().unwrap_or(false),
            Work::Seq(items) => items.iter().all(|item| self.nullable(item)),
            Work::Alt { items, .. } => items.iter().any(|item| self.nullable(item)),
            Work::Rep { op, item } => *op != Op::Many || self.nullable(item),
            Work::Diff { base, .. } => self.nullable(base),
        }
    }

    fn first(&self, node: &Work) -> u32 {
        self.edge(node, true)
    }

    fn last(&self, node: &Work) -> u32 {
        self.edge(node, false)
    }

    fn edge(&self, node: &Work, first: bool) -> u32 {
        match node {
            Work::Lit(s) => {
                char_features(if first { s.chars().next() } else { s.chars().next_back() }.expect("a text"))
            }
            Work::Class { ranges, negated } => features(ranges, *negated),
            Work::Empty | Work::Gap { .. } => 0,
            Work::Ref(name) => (if first { &self.firsts } else { &self.lasts }).get(name).copied().unwrap_or(0),
            Work::Seq(items) => {
                let mut out = 0;
                let mut visit = |item: &Work| {
                    out |= self.edge(item, first);
                    !self.nullable(item)
                };
                if first {
                    for item in items {
                        if visit(item) {
                            break;
                        }
                    }
                } else {
                    for item in items.iter().rev() {
                        if visit(item) {
                            break;
                        }
                    }
                }
                out
            }
            Work::Alt { items, .. } => items.iter().fold(0, |acc, item| acc | self.edge(item, first)),
            Work::Rep { item, .. } => self.edge(item, first),
            Work::Diff { base, .. } => self.edge(base, first),
        }
    }
}

// Each `word - keyword`, made into rules: the automaton of `word`, without the texts `keyword` lists. One written in
// a rule that takes rules is the same in each rule made of it, and is made once, named after the rule it is written in.
#[derive(Default)]
struct Diffs {
    made: Vec<(String, Work)>,
    keys: HashMap<Work, String>,
    counts: HashMap<String, usize>,
}

impl Diffs {
    fn add(&mut self, rule: &str, node: &Work) -> String {
        if let Some(known) = self.keys.get(node) {
            return known.clone();
        }
        let n = self.counts.get(rule).copied().unwrap_or(0) + 1;
        self.counts.insert(rule.to_string(), n);
        let name = if n == 1 { format!("{rule}-word") } else { format!("{rule}-word-{n}") };
        self.keys.insert(node.clone(), name.clone());
        self.made.push((name.clone(), node.clone()));
        name
    }

    // The rules of each word, and the automaton each of them is a state of.
    fn expand(
        &self,
        rules: &mut IndexMap<String, Node>,
        work: &IndexMap<String, Work>,
    ) -> Result<IndexMap<String, (Arc<Dfa>, usize)>, String> {
        let mut states = IndexMap::new();
        let resolve = |name: &str| {
            work.get(name).map(|w| Target::Work(w.clone())).ok_or_else(|| Fault::Other(format!("no rule {name}")))
        };
        for (name, node) in &self.made {
            let Work::Diff { base, minus } = node else { unreachable!("a word without texts") };
            let mut nfa = Nfa::default();
            let start = nfa.state();
            let end = nfa.build(base, start, &resolve, &HashSet::new()).map_err(Fault::said)?;
            nfa.accept(end);
            let minus = automaton(minus, &resolve).map_err(Fault::said)?;
            let dfa = Arc::new(minimize(&without(&determinize(&nfa, start), &minus)));
            for (state, rule) in emit(name, &dfa, rules) {
                states.insert(rule, (Arc::clone(&dfa), state));
            }
        }
        Ok(states)
    }
}

// What a rule of characters names, as an automaton is made of it: its part, or the automaton it is a state of.
enum Target {
    Work(Work),
    Dfa(Arc<Dfa>, usize),
}

enum Fault {
    NotRegular,
    Other(String),
}

impl Fault {
    fn said(self) -> String {
        match self {
            Fault::NotRegular => "a word is of characters only, and does not call itself".to_string(),
            Fault::Other(said) => said,
        }
    }
}

#[derive(Default)]
struct Nfa {
    edges: Vec<(usize, usize, Option<Ranges>)>,
    count: usize,
    accepting: HashSet<usize>,
}

impl Nfa {
    fn state(&mut self) -> usize {
        self.count += 1;
        self.count - 1
    }

    fn accept(&mut self, state: usize) {
        self.accepting.insert(state);
    }

    fn edge(&mut self, from: usize, to: usize, ranges: Option<Ranges>) {
        self.edges.push((from, to, ranges));
    }

    // An automaton set in this one from `from`, started at `state`, or at its start; the state it ends in.
    fn embed(&mut self, dfa: &Dfa, state: Option<usize>, from: usize) -> usize {
        let states: Vec<usize> = dfa.accepting.iter().map(|_| self.state()).collect();
        let end = self.state();
        self.edge(from, states[state.unwrap_or(dfa.start)], None);
        for (s, moves) in dfa.moves.iter().enumerate() {
            for (ranges, to) in moves {
                self.edge(states[s], states[*to], Some(ranges.clone()));
            }
            if dfa.accepting[s] {
                self.edge(states[s], end, None);
            }
        }
        end
    }

    // The automaton of a part of characters, from `from`; the state it ends in.
    fn build(
        &mut self,
        node: &Work,
        from: usize,
        rule: &dyn Fn(&str) -> Result<Target, Fault>,
        seen: &HashSet<String>,
    ) -> Result<usize, Fault> {
        match node {
            Work::Lit(s) => {
                let mut at = from;
                for ch in s.chars() {
                    let next = self.state();
                    let cp = u32::from(ch);
                    self.edge(at, next, Some(vec![(cp, cp)]));
                    at = next;
                }
                Ok(at)
            }
            Work::Class { ranges, negated } => {
                let next = self.state();
                self.edge(from, next, Some(effective(ranges, *negated)));
                Ok(next)
            }
            Work::Empty => Ok(from),
            Work::Ref(name) => match rule(name)? {
                Target::Dfa(dfa, state) => Ok(self.embed(&dfa, Some(state), from)),
                Target::Work(target) => {
                    if seen.contains(name) {
                        return Err(Fault::NotRegular);
                    }
                    let mut deeper = seen.clone();
                    deeper.insert(name.clone());
                    self.build(&target, from, rule, &deeper)
                }
            },
            Work::Seq(items) => {
                let mut at = from;
                for item in items {
                    at = self.build(item, at, rule, seen)?;
                }
                Ok(at)
            }
            Work::Alt { items, .. } => {
                let end = self.state();
                for item in items {
                    let out = self.build(item, from, rule, seen)?;
                    self.edge(out, end, None);
                }
                Ok(end)
            }
            Work::Rep { op, item } => {
                let start = self.state();
                self.edge(from, start, None);
                let end = self.build(item, start, rule, seen)?;
                let out = self.state();
                self.edge(end, out, None);
                if *op != Op::Many {
                    self.edge(start, out, None);
                }
                if *op != Op::Maybe {
                    self.edge(end, start, None);
                }
                Ok(out)
            }
            Work::Diff { base, minus } => {
                // A word without texts inside another: its own automaton, set in this one.
                let mut inner = Nfa::default();
                let start = inner.state();
                let end = inner.build(base, start, rule, seen)?;
                inner.accept(end);
                let dfa = minimize(&without(&determinize(&inner, start), &automaton(minus, rule)?));
                Ok(self.embed(&dfa, None, from))
            }
            Work::Gap { .. } => Err(Fault::Other("a word is of characters only".to_string())),
        }
    }
}

/// The ranges a set of characters takes, as the set itself when it is negated: sorted, and those that meet or
/// touch made one.
#[must_use]
pub fn effective(ranges: &[(u32, u32)], negated: bool) -> Ranges {
    let mut sorted = ranges.to_vec();
    sorted.sort_by_key(|range| range.0);
    let mut merged: Ranges = Vec::new();
    for (a, b) in sorted {
        match merged.last_mut() {
            Some(last) if a <= last.1 + 1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    if !negated {
        return merged;
    }
    let mut out = Vec::new();
    let mut at = 0;
    for (a, b) in merged {
        if a > at {
            out.push((at, a - 1));
        }
        at = b + 1;
    }
    if at <= MAX_CODE_POINT {
        out.push((at, MAX_CODE_POINT));
    }
    out
}

fn contains(ranges: &[(u32, u32)], a: u32, z: u32) -> bool {
    ranges.iter().any(|&(x, y)| x <= a && z <= y)
}

fn cuts<'a>(ranges: impl Iterator<Item = &'a (u32, u32)>) -> Vec<u32> {
    let mut cuts = BTreeSet::new();
    for &(a, b) in ranges {
        cuts.insert(a);
        cuts.insert(b + 1);
    }
    cuts.into_iter().collect()
}

fn determinize(nfa: &Nfa, start: usize) -> Dfa {
    let mut out: Vec<Vec<usize>> = vec![Vec::new(); nfa.count];
    for (at, edge) in nfa.edges.iter().enumerate() {
        out[edge.0].push(at);
    }
    let closure = |states: &[usize]| -> Vec<usize> {
        let mut seen: HashSet<usize> = states.iter().copied().collect();
        let mut stack = states.to_vec();
        while let Some(s) = stack.pop() {
            for &edge in &out[s] {
                let (_, to, ranges) = &nfa.edges[edge];
                if ranges.is_none() && seen.insert(*to) {
                    stack.push(*to);
                }
            }
        }
        let mut sorted: Vec<usize> = seen.into_iter().collect();
        sorted.sort_unstable();
        sorted
    };
    let mut keys: HashMap<Vec<usize>, usize> = HashMap::new();
    let mut sets: Vec<Vec<usize>> = Vec::new();
    let mut dfa = Dfa { start: 0, accepting: Vec::new(), moves: Vec::new() };
    let mut id = |set: Vec<usize>, sets: &mut Vec<Vec<usize>>, dfa: &mut Dfa| -> usize {
        if let Some(&known) = keys.get(&set) {
            return known;
        }
        let n = sets.len();
        keys.insert(set.clone(), n);
        dfa.accepting.push(set.iter().any(|s| nfa.accepting.contains(s)));
        dfa.moves.push(Vec::new());
        sets.push(set);
        n
    };
    id(closure(&[start]), &mut sets, &mut dfa);
    let mut n = 0;
    while n < sets.len() {
        let edges: Vec<&(usize, usize, Option<Ranges>)> = sets[n]
            .iter()
            .flat_map(|&s| out[s].iter().map(|&e| &nfa.edges[e]))
            .filter(|edge| edge.2.is_some())
            .collect();
        let points = cuts(edges.iter().flat_map(|edge| edge.2.as_ref().expect("ranges").iter()));
        let mut by_target: IndexMap<usize, Ranges> = IndexMap::new();
        for pair in points.windows(2) {
            let (a, b) = (pair[0], pair[1] - 1);
            let targets: Vec<usize> = edges
                .iter()
                .filter(|edge| contains(edge.2.as_ref().expect("ranges"), a, b))
                .map(|edge| edge.1)
                .collect();
            if targets.is_empty() {
                continue;
            }
            let to = id(closure(&targets), &mut sets, &mut dfa);
            by_target.entry(to).or_default().push((a, b));
        }
        dfa.moves[n] = by_target.into_iter().map(|(to, ranges)| (effective(&ranges, false), to)).collect();
        n += 1;
    }
    dfa
}

fn automaton(node: &Work, rule: &dyn Fn(&str) -> Result<Target, Fault>) -> Result<Dfa, Fault> {
    let mut nfa = Nfa::default();
    let start = nfa.state();
    let end = nfa.build(node, start, rule, &HashSet::new())?;
    nfa.accept(end);
    Ok(determinize(&nfa, start))
}

// What `base` takes and `minus` does not: a state is a state of each, or of `base` alone once `minus` can take
// nothing more.
fn without(base: &Dfa, minus: &Dfa) -> Dfa {
    let mut keys: HashMap<(usize, Option<usize>), usize> = HashMap::new();
    let mut pairs: Vec<(usize, Option<usize>)> = Vec::new();
    let mut out = Dfa { start: 0, accepting: Vec::new(), moves: Vec::new() };
    let mut id = |b: usize, m: Option<usize>, pairs: &mut Vec<(usize, Option<usize>)>, out: &mut Dfa| -> usize {
        if let Some(&known) = keys.get(&(b, m)) {
            return known;
        }
        let n = pairs.len();
        keys.insert((b, m), n);
        pairs.push((b, m));
        out.accepting.push(base.accepting[b] && !m.is_some_and(|m| minus.accepting[m]));
        out.moves.push(Vec::new());
        n
    };
    id(base.start, Some(minus.start), &mut pairs, &mut out);
    let mut at = 0;
    while at < pairs.len() {
        let (state, against) = pairs[at];
        let theirs: &[(Ranges, usize)] = against.map_or(&[], |against| &minus.moves[against]);
        let mut by_target: IndexMap<usize, Ranges> = IndexMap::new();
        for (ranges, to) in &base.moves[state] {
            let points = cuts(ranges.iter().chain(theirs.iter().flat_map(|(r, _)| r.iter())));
            for pair in points.windows(2) {
                let (from, until) = (pair[0], pair[1] - 1);
                if !contains(ranges, from, until) {
                    continue;
                }
                let other = theirs.iter().find(|(r, _)| contains(r, from, until)).map(|(_, to)| *to);
                let next = id(*to, other, &mut pairs, &mut out);
                by_target.entry(next).or_default().push((from, until));
            }
        }
        out.moves[at] = by_target.into_iter().map(|(to, ranges)| (effective(&ranges, false), to)).collect();
        at += 1;
    }
    out
}

// What tells a state apart: its block, and the block each of its ranges leads to.
type Signature = (usize, Vec<(u32, u32, usize)>);

// The smallest automaton that takes the same texts, with no state that leads nowhere.
fn minimize(dfa: &Dfa) -> Dfa {
    let n = dfa.accepting.len();
    // The states from which a text is taken.
    let mut live: Vec<bool> = dfa.accepting.clone();
    let mut grew = true;
    while grew {
        grew = false;
        for s in 0..n {
            if !live[s] && dfa.moves[s].iter().any(|(_, to)| live[*to]) {
                live[s] = true;
                grew = true;
            }
        }
    }
    let moves: Vec<Vec<(Ranges, usize)>> =
        dfa.moves.iter().map(|list| list.iter().filter(|(_, to)| live[*to]).cloned().collect()).collect();
    // Moore: states are told apart by whether they take, then by where each character leads; ranges that lead to the
    // same block are one, however they were cut.
    let mut block: Vec<usize> = dfa.accepting.iter().map(|&a| usize::from(a)).collect();
    loop {
        let mut keys: HashMap<Signature, usize> = HashMap::new();
        let next: Vec<usize> = (0..n)
            .map(|s| {
                let points = cuts(moves[s].iter().flat_map(|(ranges, _)| ranges.iter()));
                let mut sig: Vec<(u32, u32, usize)> = Vec::new();
                for pair in points.windows(2) {
                    let cp = pair[0];
                    let Some((_, to)) =
                        moves[s].iter().find(|(ranges, _)| ranges.iter().any(|&(a, z)| a <= cp && cp <= z))
                    else {
                        continue;
                    };
                    let (a, z, to) = (cp, pair[1] - 1, block[*to]);
                    match sig.last_mut() {
                        Some(last) if last.2 == to && last.1 + 1 == a => last.1 = z,
                        _ => sig.push((a, z, to)),
                    }
                }
                let size = keys.len();
                *keys.entry((block[s], sig)).or_insert(size)
            })
            .collect();
        let count = |blocks: &[usize]| blocks.iter().collect::<HashSet<_>>().len();
        let done = count(&next) == count(&block);
        block = next;
        if done {
            break;
        }
    }
    let mut order: IndexMap<usize, usize> = IndexMap::new();
    let mut representative: HashMap<usize, usize> = HashMap::new();
    order.insert(block[dfa.start], 0);
    representative.insert(block[dfa.start], dfa.start);
    let mut visit = VecDeque::from([dfa.start]);
    while let Some(s) = visit.pop_front() {
        for (_, to) in &moves[s] {
            let b = block[*to];
            if !order.contains_key(&b) {
                order.insert(b, order.len());
                representative.insert(b, *to);
                visit.push_back(*to);
            }
        }
    }
    let mut out = Dfa { start: 0, accepting: vec![false; order.len()], moves: vec![Vec::new(); order.len()] };
    for (b, &index) in &order {
        let s = representative[b];
        out.accepting[index] = dfa.accepting[s];
        let mut by_target: IndexMap<usize, Ranges> = IndexMap::new();
        for (ranges, to) in &moves[s] {
            by_target.entry(order[&block[*to]]).or_default().extend(ranges.iter().copied());
        }
        out.moves[index] = by_target.into_iter().map(|(to, ranges)| (effective(&ranges, false), to)).collect();
    }
    out
}

// The rules of an automaton: one for each state, the first named as the rule it stands for; each state with its rule.
fn emit(name: &str, dfa: &Dfa, rules: &mut IndexMap<String, Node>) -> Vec<(usize, String)> {
    let mut made = Vec::new();
    let state_name = |s: usize| if s == 0 { name.to_string() } else { format!("{name}-{s}") };
    // A state that takes and goes nowhere ends what is read.
    let end = |s: usize| dfa.accepting[s] && dfa.moves[s].is_empty();
    for s in 0..dfa.accepting.len() {
        if s != 0 && end(s) {
            continue;
        }
        let mut alts: Vec<Node> = dfa.moves[s]
            .iter()
            .map(|(ranges, to)| {
                let class = Node::Class { ranges: ranges.clone(), negated: false };
                if end(*to) { class } else { Node::Seq(vec![class, Node::Ref(state_name(*to))]) }
            })
            .collect();
        let some = !alts.is_empty();
        let body = match alts.len() {
            0 => Node::Empty,
            1 => alts.pop().expect("one"),
            _ => Node::Alt(alts),
        };
        rules.insert(
            state_name(s),
            if dfa.accepting[s] && some { Node::Rep { op: Op::Maybe, item: Box::new(body) } } else { body },
        );
        made.push((s, state_name(s)));
    }
    made
}

/// The automaton of a rule of characters that names no rule of the language and does not name itself: none for any
/// other. A word without texts is set in it as its own automaton.
///
/// # Panics
/// When a rule of the word names one the grammar does not have.
#[must_use]
pub fn automaton_of(core: &Core, name: &str) -> Option<Dfa> {
    if !core.lexical.contains(name) {
        return None;
    }
    let resolve = |rule: &str| -> Result<Target, Fault> {
        if let Some((dfa, state)) = core.states.get(rule) {
            return Ok(Target::Dfa(Arc::clone(dfa), *state));
        }
        if !core.lexical.contains(rule) {
            return Err(Fault::NotRegular);
        }
        Ok(Target::Work(Work::of(&core.rules[rule])))
    };
    let mut nfa = Nfa::default();
    let start = nfa.state();
    match nfa.build(&Work::Ref(name.to_string()), start, &resolve, &HashSet::new()) {
        Ok(end) => nfa.accept(end),
        Err(Fault::NotRegular) => return None,
        Err(Fault::Other(said)) => panic!("{said}"),
    }
    Some(minimize(&determinize(&nfa, start)))
}
