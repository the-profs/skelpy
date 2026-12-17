//! Texts the grammar takes, made at random from a seed: what a model held by the grammar could write. The parser is
//! given each, and reads it, or refuses it by a rule the grammar says it does not hold.

use std::collections::HashMap;

use crate::core::{Core, Node, effective};
use crate::read::Op;

// The characters a sample is written with, where a set allows them: those of a program, and one that is not ASCII.
const CHARACTERS: &str =
    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 _.,:;-+*/=<>!?()[]{}'\"#@&%\n\t\u{e9}";

/// What writes the samples of a grammar.
pub struct Sampler<'a> {
    core: &'a Core,
    height: HashMap<String, u64>,
    state: u32,
    depth: usize,
    size: usize,
}

impl<'a> Sampler<'a> {
    /// A sampler from a seed. A sample goes 24 rules deep before it takes the shortest way out of each, and writes 400
    /// pieces before it does the same everywhere.
    #[must_use]
    pub fn new(core: &'a Core, seed: u32) -> Sampler<'a> {
        let mut sampler =
            Sampler { core, height: HashMap::new(), state: if seed == 0 { 1 } else { seed }, depth: 24, size: 400 };
        sampler.heights();
        sampler
    }

    // The least depth of rules a text of each rule needs, so that a sample always ends.
    fn heights(&mut self) {
        for name in self.core.rules.keys() {
            self.height.insert(name.clone(), u64::MAX);
        }
        let mut changed = true;
        while changed {
            changed = false;
            for (name, node) in &self.core.rules {
                let h = self.of(node).saturating_add(1);
                if h < self.height[name] {
                    self.height.insert(name.clone(), h);
                    changed = true;
                }
            }
        }
    }

    fn of(&self, node: &Node) -> u64 {
        match node {
            Node::Ref(name) => self.height[name],
            Node::Seq(items) => items.iter().map(|item| self.of(item)).max().unwrap_or(0),
            Node::Alt(items) => items.iter().map(|item| self.of(item)).min().unwrap_or(u64::MAX),
            Node::Rep { op: Op::Many, item } => self.of(item),
            _ => 0,
        }
    }

    // xorshift32: the same seed makes the same samples on every machine.
    fn next(&mut self) -> u32 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.state = x;
        x
    }

    fn below(&mut self, n: usize) -> usize {
        self.next() as usize % n
    }

    /// A text of a rule.
    pub fn sample(&mut self, entry: &str) -> String {
        let mut out = Vec::new();
        self.write(&Node::Ref(entry.to_string()), 0, &mut out);
        out.concat()
    }

    fn write(&mut self, node: &Node, depth: usize, out: &mut Vec<String>) {
        let deep = depth > self.depth || out.len() > self.size;
        match node {
            Node::Lit(s) => out.push(s.clone()),
            Node::Empty => {}
            Node::Class { ranges, negated } => {
                let set = effective(ranges, *negated);
                let allowed: Vec<char> = CHARACTERS
                    .chars()
                    .filter(|&ch| set.iter().any(|&(a, b)| a <= u32::from(ch) && u32::from(ch) <= b))
                    .collect();
                let ch = if allowed.is_empty() {
                    char::from_u32(set[0].0).expect("a character")
                } else {
                    allowed[self.below(allowed.len())]
                };
                out.push(ch.to_string());
            }
            Node::Ref(name) => {
                let core = self.core;
                self.write(&core.rules[name], depth + 1, out);
            }
            Node::Seq(items) => {
                for item in items {
                    self.write(item, depth, out);
                }
            }
            Node::Alt(items) => {
                let mut choices: Vec<&Node> = items.iter().collect();
                if deep {
                    let least = items.iter().map(|item| self.of(item)).min().unwrap_or(u64::MAX);
                    choices.retain(|item| self.of(item) == least);
                }
                let choice = choices[self.below(choices.len())];
                self.write(choice, depth, out);
            }
            Node::Rep { op, item } => {
                let mut n = usize::from(*op == Op::Many);
                if !deep {
                    if *op == Op::Maybe {
                        n = self.below(2);
                    } else {
                        while n < 4 && self.below(2) == 0 {
                            n += 1;
                        }
                    }
                }
                for _ in 0..n {
                    self.write(item, depth, out);
                }
            }
        }
    }
}
