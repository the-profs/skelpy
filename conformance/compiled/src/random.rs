//! A program made at random: pures whose bodies are expressions of the forms compiled code computes, one inside
//! another as a seed draws them, so that what no one thought to write by hand is asked of both too: a condition that
//! binds a name inside another, a division inside a product, a text made of a number made of a condition, a key
//! looked for in what a function made of each number of a range. Each program is a program the checker takes, or this
//! says so and stops: what is drawn is of the kind asked for.

use crate::edges::Draw;
use std::fmt::Write;

// What a pure may read: its parameters, each of a kind, and the names of the program.
const PARAMS: [(&str, &str); 12] = [
    ("a", "Int"),
    ("b", "Int"),
    ("s", "Text"),
    ("t", "Text"),
    ("p", "Bool"),
    ("q", "Bool"),
    ("m", "Option[Int]"),
    ("n", "Option[Int]"),
    ("l", "Light"),
    ("xs", "List[Int]"),
    ("ks", "Set[Int]"),
    ("ws", "Set[Text]"),
];

const HEAD: &str = "enum Light { Red, Amber, Green }

shared base: Int = 12
shared word: Text = \"oak\"
shared lit: Bool = true

";

struct Maker {
    draw: Draw,
    // The parameters the body read, by their place.
    read: [bool; PARAMS.len()],
    // The names the conditions around bound, each a whole number.
    bound: Vec<String>,
    // How many names were bound in the body.
    names: usize,
}

impl Maker {
    fn one<'a>(&mut self, of: &[&'a str]) -> &'a str {
        of[self.draw.below(of.len())]
    }

    fn param(&mut self, name: &str) -> String {
        let at = PARAMS.iter().position(|(known, _)| *known == name).expect("a parameter");
        self.read[at] = true;
        name.to_string()
    }

    fn int(&mut self, depth: usize) -> String {
        if depth == 0 || self.draw.below(4) == 0 {
            return match self.draw.below(10) {
                0..=2 => {
                    let name = self.one(&["a", "b"]);
                    self.param(name)
                }
                3 => "base".to_string(),
                4 | 5 if !self.bound.is_empty() => self.bound[self.draw.below(self.bound.len())].clone(),
                _ => self
                    .one(&["0", "1", "2", "3", "5", "7", "10", "100", "4096", "94906266", "9007199254740991"])
                    .to_string(),
            };
        }
        let depth = depth - 1;
        match self.draw.below(15) {
            0 | 1 => format!("({} + {})", self.int(depth), self.int(depth)),
            2 | 3 => format!("({} - {})", self.int(depth), self.int(depth)),
            4 | 5 => format!("({} * {})", self.int(depth), self.int(depth)),
            6 => format!("({} / {})", self.int(depth), self.int(depth)),
            7 => format!("({} % {})", self.int(depth), self.int(depth)),
            8 => format!("(-{})", self.int(depth)),
            9 => {
                let cond = self.bool(depth);
                format!("(if {cond} {{ {} }} else {{ {} }})", self.int(depth), self.int(depth))
            }
            10 => {
                // What an Option holds, by a name that the first branch reads.
                let held = self.opt(depth);
                let name = format!("v{}", self.names);
                self.names += 1;
                self.bound.push(name.clone());
                let then = format!("({name} + {})", self.int(depth));
                self.bound.pop();
                format!("(if {held} is some({name}) {{ {then} }} else {{ {} }})", self.int(depth))
            }
            11 => format!("({}, {}).0", self.int(depth), self.bool(depth)),
            12 => format!("{}.length()", self.text(depth)),
            13 => {
                let name = self.one(&["xs", "ks", "ws"]);
                format!("{}.length()", self.param(name))
            }
            _ => format!("{}.length()", self.list(depth)),
        }
    }

    fn bool(&mut self, depth: usize) -> String {
        if depth == 0 || self.draw.below(4) == 0 {
            return match self.draw.below(6) {
                0 | 1 => {
                    let name = self.one(&["p", "q"]);
                    self.param(name)
                }
                2 => "lit".to_string(),
                3 => "true".to_string(),
                4 => "false".to_string(),
                _ => format!("({} == {})", self.param("l"), self.one(&["Red", "Amber", "Green"])),
            };
        }
        let depth = depth - 1;
        match self.draw.below(17) {
            0..=3 => {
                let op = self.one(&["<", "<=", ">", ">=", "==", "!="]);
                format!("({} {op} {})", self.int(depth), self.int(depth))
            }
            4 | 5 => {
                let op = self.one(&["<", "<=", ">", ">=", "==", "!="]);
                format!("({} {op} {})", self.text(depth), self.text(depth))
            }
            6 => {
                let op = self.one(&["==", "!="]);
                format!("({} {op} {})", self.bool(depth), self.bool(depth))
            }
            7 | 8 => format!("({} and {})", self.bool(depth), self.bool(depth)),
            9 | 10 => format!("({} or {})", self.bool(depth), self.bool(depth)),
            11 => format!("(not {})", self.bool(depth)),
            12 => format!("({} is none)", self.opt(depth)),
            13 => format!("({} is some)", self.opt(depth)),
            14 => format!("{}.contains({})", self.text(depth), self.text(depth)),
            15 => format!("{}.has({})", self.param("ks"), self.int(depth)),
            _ => format!("{}.has({})", self.param("ws"), self.text(depth)),
        }
    }

    fn text(&mut self, depth: usize) -> String {
        if depth == 0 || self.draw.below(4) == 0 {
            return match self.draw.below(8) {
                0..=2 => {
                    let name = self.one(&["s", "t"]);
                    self.param(name)
                }
                3 => "word".to_string(),
                _ => self
                    .one(&["\"\"", "\"a\"", "\"b\"", "\"né\"", "\"😀\"", "\"x y\"", "\"\u{ffff}\"", "\"\u{10000}\""])
                    .to_string(),
            };
        }
        let depth = depth - 1;
        match self.draw.below(8) {
            0 | 1 => format!("({} + {})", self.text(depth), self.text(depth)),
            2 => {
                let cond = self.bool(depth);
                format!("(if {cond} {{ {} }} else {{ {} }})", self.text(depth), self.text(depth))
            }
            // A text with holes, each an expression that holds no text written out, whose marks would end this one.
            _ => {
                let mut out = String::from("\"");
                for part in 0..=self.draw.below(3) {
                    let hole = match self.draw.below(5) {
                        0 | 1 => self.int(depth.min(1)),
                        2 => self.bool(0),
                        3 => self.param("l"),
                        _ => {
                            let name = self.one(&["s", "t"]);
                            self.param(name)
                        }
                    };
                    let _ = write!(out, "{}{{{hole}}}", ["", " ", "-", ", "][(part + self.draw.below(3)) % 4]);
                }
                out.push('"');
                out
            }
        }
    }

    // A list of whole numbers: the one given, or what a function gives of each of its values, or of each number of a
    // short range, by a name that the function reads.
    fn list(&mut self, depth: usize) -> String {
        if depth == 0 || self.draw.below(4) == 0 {
            return self.param("xs");
        }
        let depth = depth - 1;
        let over = match self.draw.below(5) {
            0 | 1 => self.param("xs"),
            2 | 3 => format!("(({} % 20)..({} % 20))", self.int(depth), self.int(depth)),
            _ => self.list(depth),
        };
        let name = format!("e{}", self.names);
        self.names += 1;
        self.bound.push(name.clone());
        let made = self.int(depth);
        self.bound.pop();
        format!("{over}.map(|{name}| {made})")
    }

    fn opt(&mut self, depth: usize) -> String {
        if depth == 0 || self.draw.below(3) == 0 {
            let name = self.one(&["m", "n"]);
            return self.param(name);
        }
        let depth = depth - 1;
        if self.draw.below(3) == 0 {
            return format!("some({})", self.int(depth));
        }
        let cond = self.bool(depth);
        let other = self.one(&["m", "n"]);
        format!("(if {cond} {{ some({}) }} else {{ {} }})", self.int(depth), self.param(other))
    }
}

/// The program of a seed: so many pures, each an expression of a kind the seed draws, as deep as it draws.
pub(crate) fn source(seed: u32, pures: usize) -> String {
    let mut out = String::from(HEAD);
    let mut maker = Maker { draw: Draw::new(seed), read: [false; PARAMS.len()], bound: Vec::new(), names: 0 };
    for at in 0..pures {
        // A pure that takes nothing is worked out as the program is compiled, and one that stops then is refused: each
        // reads a parameter.
        let (kind, body) = loop {
            maker.read = [false; PARAMS.len()];
            maker.names = 0;
            let depth = 1 + maker.draw.below(4);
            let made = match maker.draw.below(5) {
                0 => ("Int", maker.int(depth)),
                1 => ("Bool", maker.bool(depth)),
                2 => ("Text", maker.text(depth)),
                3 => ("Option[Int]", maker.opt(depth)),
                _ => ("List[Int]", maker.list(depth)),
            };
            if maker.read.contains(&true) {
                break made;
            }
        };
        let params: Vec<String> = PARAMS
            .iter()
            .zip(maker.read)
            .filter(|(_, read)| *read)
            .map(|((name, kind), _)| format!("{name}: {kind}"))
            .collect();
        let _ = writeln!(out, "pure r{at}({}) -> {kind} {{ {body} }}", params.join(", "));
    }
    out
}
