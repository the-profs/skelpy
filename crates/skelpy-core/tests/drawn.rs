//! Programs drawn at random, of lines, `var`s, loops, functions, and pures that call one another, each run by the
//! machine and by a reading of the same program written here, which copies every value it holds: what the machine
//! changes where it is, moves, or leaves on its way out of a loop, a map, or a function is held to what a copy gives. Each
//! is run as it was written, as it is shown, and as a window is sent it.

use skelpy_core::check::compile::compile;
use skelpy_core::check::program::Program;
use skelpy_core::eval::code::{Code, Kinds};
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{NoHooks, NoNames, Stop};
use skelpy_core::syntax::ast::ItemKind;
use skelpy_core::syntax::parser::parse;
use skelpy_core::syntax::show::show_written;
use skelpy_core::value::key::{Key, map_of};
use skelpy_core::value::{Held, Value};
use skelpy_core::wire::{body_value, expr_of};
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Int,
    Bool,
    List,
    Map,
    Opt,
    Held,
    Func,
}

// An enum some of whose tags hold values, as `Option` holds one, and a list among them.
const HELD: [(&str, &[Kind]); 3] = [("Empty", &[]), ("One", &[Kind::Int]), ("Two", &[Kind::Int, Kind::List])];

// A method of a list: its name, what comes after it where it gives no value of a kind drawn here, the kinds it is given,
// how many values its function takes, and what that and it give.
#[derive(Debug)]
struct Method {
    name: &'static str,
    then: &'static str,
    given: &'static [Kind],
    by: Option<(usize, Kind)>,
    gives: Kind,
}

const fn method(name: &'static str, takes: &'static [Kind], by: Option<Kind>, gives: Kind) -> Method {
    let by = if let Some(by) = by { Some((1, by)) } else { None };
    Method { name, then: "", given: takes, by, gives }
}

const EACH: [Method; 29] = [
    method("take", &[Kind::Int], None, Kind::List),
    method("skip", &[Kind::Int], None, Kind::List),
    method("take_while", &[], Some(Kind::Bool), Kind::List),
    method("skip_while", &[], Some(Kind::Bool), Kind::List),
    method("slice", &[Kind::Int, Kind::Int], None, Kind::List),
    method("reverse", &[], None, Kind::List),
    method("sort", &[], None, Kind::List),
    method("sort_by", &[], Some(Kind::Int), Kind::List),
    method("unique", &[], None, Kind::List),
    method("unique_by", &[], Some(Kind::Int), Kind::List),
    method("filter_map", &[], Some(Kind::Opt), Kind::List),
    method("flat_map", &[], Some(Kind::List), Kind::List),
    // Each with its place or with one of another list, and what is made of the two.
    Method { name: "enumerate", then: "map", given: &[], by: Some((2, Kind::Int)), gives: Kind::List },
    Method { name: "zip", then: "map", given: &[Kind::List], by: Some((2, Kind::Int)), gives: Kind::List },
    Method {
        name: "group_by",
        then: "values().flat_map(|all| all)",
        given: &[],
        by: Some((1, Kind::Int)),
        gives: Kind::List,
    },
    Method { name: "partition", then: "1", given: &[], by: Some((1, Kind::Bool)), gives: Kind::List },
    Method { name: "chunks", then: "flat_map(|all| all.reverse())", given: &[], by: None, gives: Kind::List },
    method("last", &[], None, Kind::Opt),
    method("min", &[], None, Kind::Opt),
    method("max", &[], None, Kind::Opt),
    method("min_by", &[], Some(Kind::Int), Kind::Opt),
    method("max_by", &[], Some(Kind::Int), Kind::Opt),
    method("find", &[], Some(Kind::Bool), Kind::Opt),
    method("find_index", &[], Some(Kind::Bool), Kind::Opt),
    method("index_of", &[Kind::Int], None, Kind::Opt),
    method("any", &[], Some(Kind::Bool), Kind::Bool),
    method("all", &[], Some(Kind::Bool), Kind::Bool),
    method("has", &[Kind::Int], None, Kind::Bool),
    method("count", &[], Some(Kind::Bool), Kind::Int),
];

impl Kind {
    fn written(self) -> &'static str {
        match self {
            Kind::Int => "Int",
            Kind::Bool => "Bool",
            Kind::List => "List[Int]",
            Kind::Map => "Map[Int, Int]",
            Kind::Opt => "Option[Int]",
            Kind::Held => "Held",
            Kind::Func => "pure(Int) -> Int",
        }
    }
}

// An expression. What works out a number keeps it small, so none overflows.
#[derive(Debug)]
enum E {
    Int(i64),
    Bool(bool),
    Name(String),
    None,
    Some(Box<E>),
    // A tag of `HELD` by its place there, and what it holds.
    Tag(usize, Vec<E>),
    // A case for each tag of `HELD`, with the names of what it holds.
    Match(Box<E>, Vec<(Vec<String>, Block)>),
    // `(a op b) % 997`.
    Math(&'static str, Box<E>, Box<E>),
    Compare(&'static str, Box<E>, Box<E>),
    Logic(&'static str, Box<E>, Box<E>),
    Not(Box<E>),
    If(Box<Cond>, Block, Block),
    List(Vec<E>),
    Range(Box<E>, Box<E>),
    Join(Box<E>, Box<E>),
    Length(Box<E>),
    First(Box<E>),
    Values(Box<E>),
    Pairs(Box<E>, Box<E>),
    With(Box<E>, Box<E>, Box<E>),
    Without(Box<E>, Box<E>),
    At(Box<E>, Box<E>),
    Map(Box<E>, String, Block),
    Sum(Box<E>, String, Block),
    Fold(Box<E>, Box<E>, String, String, Block),
    Filter(Box<E>, Box<E>),
    // Another method asked of a list, `EACH`, with what it is given and the function written in it.
    Each(Box<E>, &'static Method, Vec<E>, Option<(Vec<String>, Block)>),
    MapValues(Box<E>, String, Block),
    Function(String, Block),
    Apply(String, Box<E>),
    Call(usize, Vec<E>),
    Try(Box<E>),
}

#[derive(Debug)]
enum Cond {
    Holds(E),
    // The tag it is, `some` or one of `HELD`, and the names of what that holds.
    Is(E, &'static str, Vec<String>),
}

#[derive(Debug)]
struct Block {
    lines: Vec<S>,
    gives: Gives,
}

// What a block gives: a value, or that of the branch of an `if`, whose lines are of the same ones.
#[derive(Debug)]
enum Gives {
    Value(Box<E>),
    If(Box<(Cond, Block, Block)>),
}

#[derive(Debug)]
enum S {
    Let(String, E),
    Var(String, Kind, E),
    Assign(String, E),
    If(Cond, Vec<S>, Vec<S>),
    // A case for each tag of `HELD`.
    Match(E, Vec<(Vec<String>, Vec<S>)>),
    For(String, E, Vec<S>),
    // A `while` of a name of its own, which each turn begins by adding one to.
    While(String, i64, E, Vec<S>),
    Return(E),
    Break,
    Continue,
}

struct Pure {
    params: Vec<(String, Kind)>,
    gives: Kind,
    body: Block,
}

// The pure drawn last reads those before it, and itself with a smaller first number.
struct Named {
    name: String,
    kind: Kind,
    var: bool,
}

struct Drawing {
    seed: u64,
    names: Vec<Named>,
    // Where the names a line may set begin: those of the function or the pure it is in.
    own: usize,
    looping: bool,
    gives: Kind,
    // Whether a `?` may stand here, which ends the pure.
    tries: bool,
    pures: Vec<(Vec<Kind>, Kind)>,
    // Whether it may call itself.
    again: bool,
    // How much is left to draw.
    left: usize,
    counters: usize,
}

fn names_of(bound: &[(String, Kind)]) -> Vec<String> {
    bound.iter().map(|(name, _)| name.clone()).collect()
}

fn leaves(lines: &[S]) -> bool {
    matches!(lines.last(), Some(S::Return(_) | S::Break | S::Continue))
}

const NAMES: [&str; 7] = ["a", "b", "c", "d", "e", "f", "g"];

impl Drawing {
    fn below(&mut self, n: usize) -> usize {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        usize::try_from(self.seed % n as u64).expect("small")
    }

    fn small(&mut self) -> i64 {
        i64::try_from(self.below(9)).expect("small") - 2
    }

    // A name for what is bound here. A `let` may take the name of one that can be seen, and nothing else may.
    fn fresh(&mut self, taken: bool) -> String {
        let name = NAMES[self.below(NAMES.len())].to_string();
        if taken || self.names.iter().all(|held| held.name != name) {
            return name;
        }
        self.counters += 1;
        format!("n{}", self.counters)
    }

    fn seen(&mut self, kind: Kind, var: bool) -> Option<String> {
        let mut met = HashSet::new();
        let mut fit = Vec::new();
        for (at, held) in self.names.iter().enumerate().rev() {
            if met.insert(held.name.as_str()) && held.kind == kind && (!var || (held.var && at >= self.own)) {
                fit.push(held.name.clone());
            }
        }
        if fit.is_empty() { None } else { Some(fit.swap_remove(self.below(fit.len()))) }
    }

    // What is drawn with these names in sight besides, which are gone after.
    fn with<T>(&mut self, names: Vec<(String, Kind)>, draw: impl FnOnce(&mut Self) -> T) -> T {
        let from = self.names.len();
        self.names.extend(names.into_iter().map(|(name, kind)| Named { name, kind, var: false }));
        let drawn = draw(self);
        self.names.truncate(from);
        drawn
    }

    // The block of a function, whose lines set no name around it, and which a `return` in it ends.
    fn function(&mut self, names: Vec<(String, Kind)>, gives: Kind) -> Block {
        let outer = (self.own, self.looping, self.gives, self.tries, self.again);
        (self.own, self.looping, self.gives, self.tries, self.again) = (self.names.len(), false, gives, false, false);
        let drawn = self.with(names, |it| it.block(gives));
        (self.own, self.looping, self.gives, self.tries, self.again) = outer;
        drawn
    }

    fn block(&mut self, kind: Kind) -> Block {
        self.with(Vec::new(), |it| {
            let lines = it.lines();
            if it.left > 4 && it.below(4) == 0 {
                let (cond, held) = it.cond();
                let then = it.with(held, |it| it.block(kind));
                return Block { lines, gives: Gives::If(Box::new((cond, then, it.block(kind)))) };
            }
            Block { lines, gives: Gives::Value(Box::new(it.value(kind))) }
        })
    }

    // A branch of an `if` that is part of a value, whose lines change nothing around it.
    fn part(&mut self, kind: Kind, names: Vec<(String, Kind)>) -> Block {
        let outer = std::mem::replace(&mut self.own, self.names.len());
        let block = self.with(names, |it| it.block(kind));
        self.own = outer;
        block
    }

    fn lines(&mut self) -> Vec<S> {
        let n = if self.left > 6 { self.below(4) } else { 0 };
        (0..n).map(|_| self.line()).collect()
    }

    fn turns(&mut self) -> Vec<S> {
        let outer = std::mem::replace(&mut self.looping, true);
        let lines = self.with(Vec::new(), |it| {
            let first = it.line();
            let mut lines = it.lines();
            lines.insert(0, first);
            it.ending(lines)
        });
        self.looping = outer;
        lines
    }

    fn cond(&mut self) -> (Cond, Vec<(String, Kind)>) {
        match self.below(6) {
            0 => {
                let of = self.value(Kind::Opt);
                let bound = self.bound(&[Kind::Int]);
                (Cond::Is(of, "some", names_of(&bound)), bound)
            }
            1 => {
                let of = self.value(Kind::Held);
                let (tag, holds) = HELD[self.below(HELD.len())];
                let bound = self.bound(holds);
                (Cond::Is(of, tag, names_of(&bound)), bound)
            }
            _ => (Cond::Holds(self.value(Kind::Bool)), Vec::new()),
        }
    }

    // A name for each value a tag holds.
    fn bound(&mut self, holds: &[Kind]) -> Vec<(String, Kind)> {
        let mut bound: Vec<(String, Kind)> = Vec::new();
        for kind in holds {
            let name = self.with(bound.clone(), |it| it.fresh(false));
            bound.push((name, *kind));
        }
        bound
    }

    // The lines of a branch, the last of which may leave.
    fn branch(&mut self, names: Vec<(String, Kind)>) -> Vec<S> {
        self.with(names, |it| {
            let mut lines = it.lines();
            match it.below(6) {
                0 => {
                    let gives = it.gives;
                    lines.push(S::Return(it.value(gives)));
                }
                1 if it.looping => lines.push(S::Break),
                2 if it.looping => lines.push(S::Continue),
                _ => {
                    if lines.is_empty() {
                        lines.push(it.line());
                    }
                    return it.ending(lines);
                }
            }
            lines
        })
    }

    // Lines that give no value, the last of which does something: a name bound there is read by nothing.
    fn ending(&mut self, mut lines: Vec<S>) -> Vec<S> {
        while matches!(lines.last(), Some(S::Let(..) | S::Var(..))) {
            lines.pop();
            self.names.pop();
        }
        if lines.is_empty() {
            let kind = [Kind::Int, Kind::List][self.below(2)];
            let gives = self.gives;
            lines.push(match self.seen(kind, true) {
                Some(name) => S::Assign(name, self.value(kind)),
                None => S::Return(self.value(gives)),
            });
        }
        lines
    }

    fn kind(&mut self) -> Kind {
        let twice = [Kind::Int, Kind::List, Kind::Held][self.below(3)];
        [twice, twice, twice, Kind::Bool, Kind::Map, Kind::Opt, Kind::Func][self.below(7)]
    }

    fn line(&mut self) -> S {
        self.left = self.left.saturating_sub(1);
        match self.below(if self.left > 8 { 10 } else { 5 }) {
            0 => {
                let kind = self.kind();
                let value = self.value(kind);
                let name = self.fresh(true);
                self.names.push(Named { name: name.clone(), kind, var: false });
                S::Let(name, value)
            }
            1 => {
                let kind = self.kind();
                let value = self.value(kind);
                let name = self.fresh(false);
                self.names.push(Named { name: name.clone(), kind, var: true });
                S::Var(name, kind, value)
            }
            2..=4 => {
                let kind = self.kind();
                let Some(name) = self.seen(kind, true) else { return self.line_of_its_own() };
                S::Assign(name, self.value(kind))
            }
            5 | 6 => {
                let (cond, held) = self.cond();
                let then = self.branch(held);
                let mut els = if self.below(2) == 0 { self.branch(Vec::new()) } else { Vec::new() };
                // One of the two goes on, or no line after it is reached.
                if leaves(&then) && leaves(&els) {
                    els.clear();
                }
                S::If(cond, then, els)
            }
            7 => {
                let of = self.value(Kind::Held);
                let mut arms: Vec<(Vec<String>, Vec<S>)> = HELD
                    .iter()
                    .map(|(_, holds)| {
                        let bound = self.bound(holds);
                        (names_of(&bound), if self.below(3) == 0 { Vec::new() } else { self.branch(bound) })
                    })
                    .collect();
                if arms.iter().all(|(_, lines)| leaves(lines)) {
                    arms[0].1.clear();
                }
                S::Match(of, arms)
            }
            8 => {
                let list = self.value(Kind::List);
                let item = self.fresh(false);
                let body = self.with(vec![(item.clone(), Kind::Int)], Drawing::turns);
                S::For(item, list, body)
            }
            _ => {
                self.counters += 1;
                let turn = format!("t{}", self.counters);
                let most = 1 + self.small().abs();
                self.with(vec![(turn.clone(), Kind::Int)], |it| {
                    let when = it.value(Kind::Bool);
                    S::While(turn, most, when, it.turns())
                })
            }
        }
    }

    fn line_of_its_own(&mut self) -> S {
        let value = self.value(Kind::Int);
        let name = self.fresh(false);
        self.names.push(Named { name: name.clone(), kind: Kind::Int, var: true });
        S::Var(name, Kind::Int, value)
    }

    // A method of a list that gives this kind.
    fn each(&mut self, kind: Kind) -> E {
        let fit: Vec<&Method> = EACH.iter().filter(|one| one.gives == kind).collect();
        let method = fit[self.below(fit.len())];
        let list = Box::new(self.value(Kind::List));
        let given = method.given.iter().map(|kind| self.value(*kind)).collect();
        let by = method.by.map(|(takes, gives)| {
            let bound = self.bound(&[Kind::Int, Kind::Int][..takes]);
            (names_of(&bound), self.function(bound, gives))
        });
        E::Each(list, method, given, by)
    }

    #[allow(clippy::too_many_lines)]
    fn value(&mut self, kind: Kind) -> E {
        if (self.left == 0 || self.below(3) == 0)
            && let Some(name) = self.seen(kind, false)
        {
            return E::Name(name);
        }
        if self.left == 0 {
            return self.least(kind);
        }
        self.left -= 1;
        // What any kind may be.
        match self.below(15) {
            3 => {
                let of = Box::new(self.value(Kind::Held));
                let arm = |holds: &[Kind]| {
                    let bound = self.bound(holds);
                    (names_of(&bound), self.part(kind, bound))
                };
                return E::Match(of, HELD.iter().map(|(_, holds)| *holds).map(arm).collect());
            }
            0 => {
                let (cond, held) = self.cond();
                let then = self.part(kind, held);
                return E::If(Box::new(cond), then, self.part(kind, Vec::new()));
            }
            1 if self.pures.iter().any(|(_, gives)| *gives == kind) => {
                let fit: Vec<usize> = (0..self.pures.len()).filter(|at| self.pures[*at].1 == kind).collect();
                let at = fit[self.below(fit.len())];
                let params = self.pures[at].0.clone();
                return E::Call(at, params.into_iter().map(|kind| self.value(kind)).collect());
            }
            2 if self.again && self.gives == kind => {
                let less = E::Math("-", Box::new(E::Name("n".into())), Box::new(E::Int(1)));
                return E::Call(self.pures.len(), vec![less, self.value(Kind::List)]);
            }
            _ => {}
        }
        match kind {
            Kind::Int => match self.below(13) {
                12 => self.each(kind),
                0..=2 => {
                    let op = ["+", "-", "*"][self.below(3)];
                    E::Math(op, Box::new(self.value(Kind::Int)), Box::new(self.value(Kind::Int)))
                }
                3 => E::Length(Box::new(self.value(Kind::List))),
                4 => {
                    let list = Box::new(self.value(Kind::List));
                    let item = self.fresh(false);
                    let body = self.function(vec![(item.clone(), Kind::Int)], Kind::Int);
                    E::Sum(list, item, body)
                }
                5 => {
                    let (list, from) = (Box::new(self.value(Kind::List)), Box::new(self.value(Kind::Int)));
                    let sum = self.fresh(false);
                    let names = self.with(vec![(sum.clone(), Kind::Int)], |it| (sum, it.fresh(false)));
                    let (sum, item) = names;
                    let bound = vec![(sum.clone(), Kind::Int), (item.clone(), Kind::Int)];
                    let body = self.function(bound, Kind::Int);
                    E::Fold(list, from, sum, item, body)
                }
                6 | 7 => match self.seen(Kind::Func, false) {
                    Some(name) => E::Apply(name, Box::new(self.value(Kind::Int))),
                    None => E::Int(self.small()),
                },
                8 | 9 if self.tries => E::Try(Box::new(self.value(Kind::Opt))),
                _ => E::Int(self.small()),
            },
            Kind::Bool => match self.below(7) {
                5 | 6 => self.each(kind),
                0 => E::Logic(
                    ["and", "or"][self.below(2)],
                    Box::new(self.value(Kind::Bool)),
                    Box::new(self.value(Kind::Bool)),
                ),
                1 => E::Not(Box::new(self.value(Kind::Bool))),
                2 => {
                    let of = [Kind::List, Kind::Map, Kind::Held][self.below(3)];
                    E::Compare("==", Box::new(self.value(of)), Box::new(self.value(of)))
                }
                _ => {
                    let op = ["<", ">=", "==", "!="][self.below(4)];
                    E::Compare(op, Box::new(self.value(Kind::Int)), Box::new(self.value(Kind::Int)))
                }
            },
            Kind::List => match self.below(18) {
                8..=17 => self.each(kind),
                0 | 1 => {
                    let n = 1 + self.below(3);
                    E::List((0..n).map(|_| self.value(Kind::Int)).collect())
                }
                2 => E::Range(Box::new(self.value(Kind::Int)), Box::new(E::Int(self.small()))),
                3 | 4 => E::Join(Box::new(self.value(Kind::List)), Box::new(self.value(Kind::List))),
                5 => {
                    let list = Box::new(self.value(Kind::List));
                    let item = self.fresh(false);
                    let body = self.function(vec![(item.clone(), Kind::Int)], Kind::Int);
                    E::Map(list, item, body)
                }
                6 => {
                    let list = Box::new(self.value(Kind::List));
                    let item = self.fresh(false);
                    let body = self.function(vec![(item.clone(), Kind::Int)], Kind::Bool);
                    E::Filter(list, Box::new(E::Function(item, body)))
                }
                _ => E::Values(Box::new(self.value(Kind::Map))),
            },
            Kind::Map => match self.below(5) {
                4 => {
                    let map = Box::new(self.value(Kind::Map));
                    let item = self.fresh(false);
                    let body = self.function(vec![(item.clone(), Kind::Int)], Kind::Int);
                    E::MapValues(map, item, body)
                }
                0 => E::Pairs(Box::new(self.value(Kind::Int)), Box::new(self.value(Kind::Int))),
                1 | 2 => E::With(
                    Box::new(self.value(Kind::Map)),
                    Box::new(self.value(Kind::Int)),
                    Box::new(self.value(Kind::Int)),
                ),
                _ => E::Without(Box::new(self.value(Kind::Map)), Box::new(self.value(Kind::Int))),
            },
            Kind::Opt => match self.below(8) {
                4..=7 => self.each(kind),
                0 => E::First(Box::new(self.value(Kind::List))),
                1 => E::At(Box::new(self.value(Kind::Map)), Box::new(self.value(Kind::Int))),
                2 => E::Some(Box::new(self.value(Kind::Int))),
                _ => E::None,
            },
            Kind::Held => {
                let tag = self.below(HELD.len() + 1).min(HELD.len() - 1);
                E::Tag(tag, HELD[tag].1.iter().map(|kind| self.value(*kind)).collect())
            }
            Kind::Func => {
                let param = self.fresh(false);
                let body = self.function(vec![(param.clone(), Kind::Int)], Kind::Int);
                E::Function(param, body)
            }
        }
    }

    // The least of a kind.
    fn least(&mut self, kind: Kind) -> E {
        match kind {
            Kind::Int => E::Int(self.small()),
            Kind::Bool => E::Bool(self.below(2) == 0),
            Kind::List => E::List(vec![E::Int(self.small())]),
            Kind::Map => E::Pairs(Box::new(E::Int(1)), Box::new(E::Int(2))),
            Kind::Opt => E::None,
            Kind::Held => E::Tag(1, vec![E::Int(self.small())]),
            Kind::Func => {
                let param = self.fresh(false);
                E::Function(param.clone(), Block { lines: Vec::new(), gives: Gives::Value(Box::new(E::Name(param))) })
            }
        }
    }

    fn pure(&mut self, params: &[(&str, Kind)], gives: Kind, again: bool, most: usize) -> Pure {
        let params: Vec<(String, Kind)> = params.iter().map(|(name, kind)| ((*name).to_string(), *kind)).collect();
        self.names = params.iter().map(|(name, kind)| Named { name: name.clone(), kind: *kind, var: false }).collect();
        (self.own, self.looping, self.gives) = (0, false, gives);
        (self.tries, self.again, self.left) = (gives == Kind::Opt, again, most);
        let mut body = self.block(gives);
        if again {
            // It ends when its first number is spent.
            let spent = Cond::Holds(E::Compare("<", Box::new(E::Name("n".into())), Box::new(E::Int(1))));
            self.left = 0;
            self.names.truncate(params.len());
            body.lines.insert(0, S::If(spent, vec![S::Return(self.value(gives))], Vec::new()));
        }
        self.pures.push((params.iter().map(|(_, kind)| *kind).collect(), gives));
        Pure { params, gives, body }
    }
}

// The program as it is written.
struct Text(String, usize);

impl Text {
    fn line(&mut self) {
        self.0.push('\n');
        self.0.extend(std::iter::repeat_n("  ", self.1));
    }

    fn put(&mut self, text: &str) {
        self.0.push_str(text);
    }

    fn within(&mut self, head: &str, put: impl FnOnce(&mut Self)) {
        self.put("{");
        self.put(head);
        self.1 += 1;
        put(self);
        self.1 -= 1;
        self.line();
        self.put("}");
    }

    fn block(&mut self, head: &str, block: &Block) {
        self.within(head, |it| {
            it.lines(&block.lines);
            it.line();
            match &block.gives {
                Gives::Value(e) => it.value(e),
                Gives::If(one) => {
                    it.put("if ");
                    it.cond(&one.0);
                    it.put(" ");
                    it.block("", &one.1);
                    it.put(" else ");
                    it.block("", &one.2);
                }
            }
        });
    }

    fn cond(&mut self, cond: &Cond) {
        match cond {
            Cond::Holds(e) => self.value(e),
            Cond::Is(e, tag, names) => {
                self.value(e);
                self.put(" is ");
                self.case(tag, names);
            }
        }
    }

    fn case(&mut self, tag: &str, names: &[String]) {
        self.put(tag);
        if !names.is_empty() {
            let _ = write!(self.0, "({})", names.join(", "));
        }
    }

    // A case for each tag, one on each line, and what each does.
    fn cases<T>(&mut self, of: &E, arms: &[(Vec<String>, T)], mut put: impl FnMut(&mut Self, &T)) {
        self.put("match ");
        self.value(of);
        self.put(" ");
        self.within("", |it| {
            for ((tag, _), (names, does)) in HELD.iter().zip(arms) {
                it.line();
                it.case(tag, names);
                it.put(" -> ");
                put(it, does);
            }
        });
    }

    fn lines(&mut self, lines: &[S]) {
        for line in lines {
            self.line();
            match line {
                S::Let(name, e) => {
                    let _ = write!(self.0, "let {name} = ");
                    self.value(e);
                }
                S::Var(name, kind, e) => {
                    let _ = write!(self.0, "var {name}: {} = ", kind.written());
                    self.value(e);
                }
                S::Assign(name, e) => {
                    let _ = write!(self.0, "{name} = ");
                    self.value(e);
                }
                S::If(cond, then, els) => {
                    self.put("if ");
                    self.cond(cond);
                    self.put(" ");
                    self.within("", |it| it.lines(then));
                    if !els.is_empty() {
                        self.put(" else ");
                        self.within("", |it| it.lines(els));
                    }
                }
                S::Match(of, arms) => self.cases(of, arms, |it, lines| it.within("", |it| it.lines(lines))),
                S::For(item, list, body) => {
                    let _ = write!(self.0, "for {item} in ");
                    self.value(list);
                    self.put(" ");
                    self.within("", |it| it.lines(body));
                }
                S::While(turn, most, when, body) => {
                    let _ = write!(self.0, "var {turn}: Int = 0");
                    self.line();
                    let _ = write!(self.0, "while {turn} < {most} and ");
                    self.value(when);
                    self.put(" ");
                    self.within("", |it| {
                        it.line();
                        let _ = write!(it.0, "{turn} = {turn} + 1");
                        it.lines(body);
                    });
                }
                S::Return(e) => {
                    self.put("return ");
                    self.value(e);
                }
                S::Break => self.put("break"),
                S::Continue => self.put("continue"),
            }
        }
    }

    fn call(&mut self, name: &str, args: &[&E]) {
        self.put(name);
        self.put("(");
        self.each(args.iter().copied());
        self.put(")");
    }

    fn each<'e>(&mut self, items: impl Iterator<Item = &'e E>) {
        for (n, item) in items.enumerate() {
            if n > 0 {
                self.put(", ");
            }
            self.value(item);
        }
    }

    fn two(&mut self, a: &E, op: &str, b: &E) {
        self.put("(");
        self.value(a);
        let _ = write!(self.0, " {op} ");
        self.value(b);
        self.put(")");
    }

    fn method(&mut self, of: &E, name: &str, args: &[&E]) {
        self.put("(");
        self.value(of);
        self.put(").");
        self.call(name, args);
    }

    // What a method makes of a list with the function written in it.
    fn over(&mut self, list: &E, name: &str, from: Option<&E>, takes: &str, body: &Block) {
        self.put("(");
        self.value(list);
        let _ = write!(self.0, ").{name}(");
        if let Some(from) = from {
            self.value(from);
            self.put(", ");
        }
        let _ = write!(self.0, "|{takes}| ");
        self.block("", body);
        self.put(")");
    }

    // A method of a list, with what is asked of what it gives.
    fn asked(&mut self, list: &E, method: &Method, given: &[E], by: Option<&(Vec<String>, Block)>) {
        self.put("(");
        let is_after = method.then == "map";
        match by {
            Some((names, body)) if !is_after => self.over(list, method.name, None, &names[0], body),
            _ if method.name == "chunks" => self.method(list, method.name, &[&E::Int(2)]),
            _ => self.method(list, method.name, &given.iter().collect::<Vec<_>>()),
        }
        match by {
            Some((names, body)) if is_after => {
                let _ = write!(self.0, ".map(|({})| ", names.join(", "));
                self.block("", body);
                self.put(")");
            }
            _ if method.then.is_empty() => {}
            _ => {
                let _ = write!(self.0, ".{}", method.then);
            }
        }
        self.put(")");
    }

    fn value(&mut self, e: &E) {
        match e {
            E::Int(n) if *n < 0 => {
                let _ = write!(self.0, "({n})");
            }
            E::Int(n) => {
                let _ = write!(self.0, "{n}");
            }
            E::Bool(b) => {
                let _ = write!(self.0, "{b}");
            }
            E::Name(name) => self.put(name),
            E::None => self.put("none"),
            E::Some(e) => self.call("some", &[e]),
            E::Tag(tag, holds) if holds.is_empty() => self.put(HELD[*tag].0),
            E::Tag(tag, holds) => self.call(HELD[*tag].0, &holds.iter().collect::<Vec<_>>()),
            E::Match(of, arms) => {
                self.put("(");
                self.cases(of, arms, |it, block| it.block("", block));
                self.put(")");
            }
            E::Math(op, a, b) => {
                self.put("(");
                self.two(a, op, b);
                self.put(" % 997)");
            }
            E::Compare(op, a, b) | E::Logic(op, a, b) => self.two(a, op, b),
            E::Not(a) => {
                self.put("(not ");
                self.value(a);
                self.put(")");
            }
            E::If(cond, then, els) => {
                self.put("(if ");
                self.cond(cond);
                self.put(" ");
                self.block("", then);
                self.put(" else ");
                self.block("", els);
                self.put(")");
            }
            E::List(items) => {
                self.put("[");
                self.each(items.iter());
                self.put("]");
            }
            E::Range(a, b) => self.two(a, "..", b),
            E::Join(a, b) => self.two(a, "+", b),
            E::Length(list) => self.method(list, "length", &[]),
            E::First(list) => self.method(list, "first", &[]),
            E::Values(map) => self.method(map, "values", &[]),
            E::Pairs(key, value) => {
                self.put("[");
                self.value(key);
                self.put(": ");
                self.value(value);
                self.put("]");
            }
            E::With(map, key, value) => self.method(map, "with", &[key, value]),
            E::Without(map, key) => self.method(map, "without", &[key]),
            E::At(map, key) => {
                self.put("(");
                self.value(map);
                self.put(")[");
                self.value(key);
                self.put("]");
            }
            E::Map(list, item, body) => self.over(list, "map", None, item, body),
            E::Sum(list, item, body) => {
                self.put("(");
                self.over(list, "sum", None, item, body);
                self.put(" % 997)");
            }
            E::Fold(list, from, sum, item, body) => {
                self.over(list, "fold", Some(from), &format!("{sum}, {item}"), body);
            }
            E::Filter(list, keep) => self.method(list, "filter", &[keep]),
            E::MapValues(map, item, body) => self.over(map, "map_values", None, item, body),
            E::Each(list, method, given, by) => self.asked(list, method, given, by.as_ref()),
            E::Function(param, body) => {
                let _ = write!(self.0, "|{param}: Int| ");
                self.block("", body);
            }
            E::Apply(name, arg) => self.call(name, &[arg]),
            E::Call(at, args) => self.call(&format!("p{at}"), &args.iter().collect::<Vec<_>>()),
            E::Try(e) => {
                self.put("(");
                self.value(e);
                self.put(")?");
            }
        }
    }
}

fn written(pures: &[Pure], bodies: Option<&[String]>) -> String {
    let tag = |(tag, holds): &(&str, &[Kind])| match holds {
        [] => (*tag).to_string(),
        holds => format!("{tag}({})", holds.iter().map(|kind| kind.written()).collect::<Vec<_>>().join(", ")),
    };
    let mut out = Text(format!("enum Held {{ {} }}\n", HELD.iter().map(tag).collect::<Vec<_>>().join(", ")), 0);
    for (at, pure) in pures.iter().enumerate() {
        let params: Vec<String> =
            pure.params.iter().map(|(name, kind)| format!("{name}: {}", kind.written())).collect();
        let _ = write!(out.0, "pure p{at}({}) -> {} ", params.join(", "), pure.gives.written());
        match bodies {
            Some(bodies) if bodies[at].starts_with('{') => out.put(&bodies[at]),
            Some(bodies) => {
                let _ = write!(out.0, "{{\n  {}\n}}", bodies[at]);
            }
            None => out.block("", &pure.body),
        }
        out.put("\n");
    }
    out.0
}

// A value, as this reads it.
#[derive(Clone)]
enum V<'p> {
    Int(i64),
    Bool(bool),
    List(Vec<i64>),
    Map(BTreeMap<i64, i64>),
    Opt(Option<i64>),
    Held(usize, Vec<V<'p>>),
    Func(Rc<(&'p str, &'p Block, Names<'p>)>),
}

type Names<'p> = Vec<(&'p str, V<'p>)>;

impl V<'_> {
    fn int(&self) -> i64 {
        if let V::Int(n) = self { *n } else { panic!("an int") }
    }

    fn list(self) -> Vec<i64> {
        if let V::List(items) = self { items } else { panic!("a list") }
    }

    fn holds(&self) -> bool {
        if let V::Bool(b) = self { *b } else { panic!("a truth") }
    }

    fn value(&self) -> Value {
        match self {
            V::Int(n) => Value::Int(*n),
            V::Bool(b) => Value::Bool(*b),
            V::List(items) => Value::List(items.iter().copied().map(Value::Int).collect()),
            V::Map(map) => Value::Map(map_of(
                map.iter()
                    .map(|(key, value)| (Key::of(Value::Int(*key)).expect("a key"), Value::Int(*value)))
                    .collect(),
            )),
            V::Opt(None) => Value::None,
            V::Opt(Some(n)) => Value::Some(Arc::new(Value::Int(*n))),
            V::Held(tag, holds) if holds.is_empty() => Value::Tag(HELD[*tag].0.into()),
            V::Held(tag, holds) => Value::Held(Held::new(HELD[*tag].0.into(), holds.iter().map(V::value))),
            V::Func(_) => panic!("a function is no value of a pure here"),
        }
    }
}

// Why the lines after one do not run.
enum Leave<'p> {
    Break,
    Continue,
    Return(V<'p>),
    // The program is longer than this reads.
    Long,
}

struct Reading<'p> {
    pures: &'p [Pure],
    names: Names<'p>,
    left: usize,
    deep: usize,
}

impl<'p> Reading<'p> {
    fn within<T>(
        &mut self,
        names: Names<'p>,
        read: impl FnOnce(&mut Self) -> Result<T, Leave<'p>>,
    ) -> Result<T, Leave<'p>> {
        let from = self.names.len();
        self.names.extend(names);
        let got = read(self);
        self.names.truncate(from);
        got
    }

    fn block(&mut self, block: &'p Block) -> Result<V<'p>, Leave<'p>> {
        self.within(Vec::new(), |it| {
            it.lines(&block.lines)?;
            match &block.gives {
                Gives::Value(e) => it.value(e),
                Gives::If(one) => match it.cond(&one.0)? {
                    Some(names) => it.within(names, |it| it.block(&one.1)),
                    None => it.block(&one.2),
                },
            }
        })
    }

    fn cond(&mut self, cond: &'p Cond) -> Result<Option<Names<'p>>, Leave<'p>> {
        Ok(match cond {
            Cond::Holds(e) => self.value(e)?.holds().then(Vec::new),
            Cond::Is(e, tag, names) => match self.value(e)? {
                V::Opt(found) => found.map(|n| vec![(names[0].as_str(), V::Int(n))]),
                V::Held(is, holds) => {
                    (HELD[is].0 == *tag).then(|| names.iter().map(String::as_str).zip(holds).collect())
                }
                _ => panic!("one of many"),
            },
        })
    }

    // The case of a `match` that takes what it is of, with the names of what that holds.
    fn case<T>(&mut self, of: &'p E, arms: &'p [(Vec<String>, T)]) -> Result<(Names<'p>, &'p T), Leave<'p>> {
        let V::Held(tag, holds) = self.value(of)? else { panic!("a tag") };
        let (names, does) = &arms[tag];
        Ok((names.iter().map(String::as_str).zip(holds).collect(), does))
    }

    // A turn of a loop, and whether the loop goes on.
    fn turn(&mut self, names: Names<'p>, body: &'p [S]) -> Result<bool, Leave<'p>> {
        match self.within(names, |it| it.lines(body)) {
            Ok(()) | Err(Leave::Continue) => Ok(true),
            Err(Leave::Break) => Ok(false),
            Err(leave) => Err(leave),
        }
    }

    fn lines(&mut self, lines: &'p [S]) -> Result<(), Leave<'p>> {
        for line in lines {
            match line {
                S::Let(name, e) | S::Var(name, _, e) => {
                    let value = self.value(e)?;
                    self.names.push((name.as_str(), value));
                }
                S::Assign(name, e) => {
                    let value = self.value(e)?;
                    let place = self.names.iter_mut().rev().find(|(held, _)| *held == name).expect("a var");
                    place.1 = value;
                }
                S::If(cond, then, els) => match self.cond(cond)? {
                    Some(names) => self.within(names, |it| it.lines(then))?,
                    None => self.within(Vec::new(), |it| it.lines(els))?,
                },
                S::Match(of, arms) => {
                    let (names, lines) = self.case(of, arms)?;
                    self.within(names, |it| it.lines(lines))?;
                }
                S::For(item, list, body) => {
                    for n in self.value(list)?.list() {
                        if !self.turn(vec![(item.as_str(), V::Int(n))], body)? {
                            break;
                        }
                    }
                }
                S::While(turn, most, when, body) => {
                    self.names.push((turn.as_str(), V::Int(0)));
                    let at = self.names.len() - 1;
                    while self.names[at].1.int() < *most && self.value(when)?.holds() {
                        self.names[at].1 = V::Int(self.names[at].1.int() + 1);
                        if !self.turn(Vec::new(), body)? {
                            break;
                        }
                    }
                }
                S::Return(e) => return Err(Leave::Return(self.value(e)?)),
                S::Break => return Err(Leave::Break),
                S::Continue => return Err(Leave::Continue),
            }
        }
        Ok(())
    }

    // What a pure or a function gives, with the names it sees alone.
    fn called(&mut self, names: Names<'p>, body: &'p Block) -> Result<V<'p>, Leave<'p>> {
        if self.deep == 40 {
            return Err(Leave::Long);
        }
        self.deep += 1;
        let outer = std::mem::replace(&mut self.names, names);
        let gave = self.block(body);
        self.names = outer;
        self.deep -= 1;
        match gave {
            Err(Leave::Return(value)) => Ok(value),
            gave => gave,
        }
    }

    // What the function written in a method gives, which sees the names around it.
    fn over(&mut self, given: Names<'p>, body: &'p Block) -> Result<V<'p>, Leave<'p>> {
        let mut names = self.names.clone();
        names.extend(given);
        self.called(names, body)
    }

    fn apply(&mut self, function: &V<'p>, arg: i64) -> Result<V<'p>, Leave<'p>> {
        let V::Func(function) = function else { panic!("a function") };
        let mut names = function.2.clone();
        names.push((function.0, V::Int(arg)));
        self.called(names, function.1)
    }

    // What a method of `EACH` gives, each written out the plainest way: what its function gives of every value, and then
    // what is made of those.
    fn asked(
        &mut self,
        method: &Method,
        list: Vec<i64>,
        given: &[V<'p>],
        by: Option<&'p (Vec<String>, Block)>,
    ) -> Result<V<'p>, Leave<'p>> {
        let place = |at: usize| i64::try_from(at).expect("small");
        let size = |at: usize| usize::try_from(given[at].int()).unwrap_or(0);
        let mut made = Vec::new();
        if let Some((names, body)) = by {
            for (at, n) in list.iter().enumerate() {
                let values = match (names.len(), given) {
                    (1, _) => vec![*n],
                    (_, []) => vec![place(at), *n],
                    (_, [other, ..]) => match other.clone().list().get(at) {
                        Some(other) => vec![*n, *other],
                        None => break,
                    },
                };
                let names = names.iter().map(String::as_str).zip(values.into_iter().map(V::Int)).collect();
                made.push(self.over(names, body)?);
            }
        }
        let both = || made.iter().zip(&list);
        let holding = || made.iter().take_while(|one| one.holds()).count();
        let first_of = |keys: Vec<i64>| {
            let first = keys.iter().enumerate().filter(|(at, key)| !keys[..*at].contains(key));
            first.map(|(at, _)| list[at]).collect::<Vec<i64>>()
        };
        let keys = || made.iter().map(V::int).collect::<Vec<i64>>();
        let ordered = || {
            let mut all: Vec<(i64, i64)> = keys().into_iter().zip(list.iter().copied()).collect();
            all.sort_by_key(|(key, _)| *key);
            all.into_iter().map(|(_, n)| n).collect::<Vec<i64>>()
        };
        Ok(match method.name {
            "take" => V::List(list.iter().copied().take(size(0)).collect()),
            "skip" => V::List(list.iter().copied().skip(size(0)).collect()),
            "take_while" => V::List(list[..holding()].to_vec()),
            "skip_while" => V::List(list[holding()..].to_vec()),
            "slice" => V::List(list.iter().copied().take(size(1)).skip(size(0)).collect()),
            "reverse" => V::List(list.iter().rev().copied().collect()),
            "sort" => {
                let mut list = list;
                list.sort_unstable();
                V::List(list)
            }
            "sort_by" | "group_by" => V::List(ordered()),
            "unique" => V::List(first_of(list.clone())),
            "unique_by" => V::List(first_of(keys())),
            "filter_map" => V::List(
                made.iter().filter_map(|one| if let V::Opt(n) = one { *n } else { panic!("an option") }).collect(),
            ),
            "flat_map" => V::List(made.into_iter().flat_map(V::list).collect()),
            "enumerate" | "zip" => V::List(keys()),
            "partition" => V::List(both().filter(|(one, _)| !one.holds()).map(|(_, n)| *n).collect()),
            "chunks" => V::List(list.chunks(2).flat_map(|two| two.iter().rev().copied()).collect()),
            "last" => V::Opt(list.last().copied()),
            "min" => V::Opt(list.iter().copied().min()),
            "max" => V::Opt(list.iter().copied().max()),
            "min_by" => V::Opt(both().min_by_key(|(key, _)| key.int()).map(|(_, n)| *n)),
            "max_by" => V::Opt(both().max_by_key(|(key, _)| key.int()).map(|(_, n)| *n)),
            "find" => V::Opt(both().find(|(one, _)| one.holds()).map(|(_, n)| *n)),
            "find_index" => V::Opt(made.iter().position(V::holds).map(place)),
            "index_of" => V::Opt(list.iter().position(|n| *n == given[0].int()).map(place)),
            "any" => V::Bool(made.iter().any(V::holds)),
            "all" => V::Bool(made.iter().all(V::holds)),
            "has" => V::Bool(list.contains(&given[0].int())),
            "count" => V::Int(place(made.iter().filter(|one| one.holds()).count())),
            name => panic!("{name} is a method of a list"),
        })
    }

    #[allow(clippy::too_many_lines)]
    fn value(&mut self, e: &'p E) -> Result<V<'p>, Leave<'p>> {
        self.left = self.left.checked_sub(1).ok_or(Leave::Long)?;
        let small = |n: i64| V::Int(n % 997);
        Ok(match e {
            E::Int(n) => V::Int(*n),
            E::Bool(b) => V::Bool(*b),
            E::Name(name) => self.names.iter().rev().find(|(held, _)| *held == name).expect("a name").1.clone(),
            E::None => V::Opt(None),
            E::Some(e) => V::Opt(Some(self.value(e)?.int())),
            E::Tag(tag, holds) => V::Held(*tag, holds.iter().map(|e| self.value(e)).collect::<Result<_, Leave<'p>>>()?),
            E::Match(of, arms) => {
                let (names, block) = self.case(of, arms)?;
                self.within(names, |it| it.block(block))?
            }
            E::Math(op, a, b) => {
                let (a, b) = (self.value(a)?.int(), self.value(b)?.int());
                small(match *op {
                    "+" => a + b,
                    "-" => a - b,
                    _ => a * b,
                })
            }
            E::Compare(op, a, b) => {
                let (a, b) = (self.value(a)?, self.value(b)?);
                V::Bool(match (a, b) {
                    (V::Int(a), V::Int(b)) => match *op {
                        "<" => a < b,
                        ">=" => a >= b,
                        "==" => a == b,
                        _ => a != b,
                    },
                    (V::List(a), V::List(b)) => a == b,
                    (V::Map(a), V::Map(b)) => a == b,
                    (a @ V::Held(..), b @ V::Held(..)) => a.value() == b.value(),
                    _ => panic!("two of a kind"),
                })
            }
            E::Logic(op, a, b) => {
                let a = self.value(a)?.holds();
                V::Bool(if *op == "and" { a && self.value(b)?.holds() } else { a || self.value(b)?.holds() })
            }
            E::Not(a) => V::Bool(!self.value(a)?.holds()),
            E::If(cond, then, els) => match self.cond(cond)? {
                Some(names) => self.within(names, |it| it.block(then))?,
                None => self.block(els)?,
            },
            E::List(items) => {
                V::List(items.iter().map(|item| Ok(self.value(item)?.int())).collect::<Result<_, Leave<'p>>>()?)
            }
            E::Range(a, b) => V::List((self.value(a)?.int()..self.value(b)?.int()).collect()),
            E::Join(a, b) => {
                let (mut a, b) = (self.value(a)?.list(), self.value(b)?.list());
                a.extend(b);
                self.left = self.left.checked_sub(a.len()).ok_or(Leave::Long)?;
                V::List(a)
            }
            E::Length(list) => V::Int(i64::try_from(self.value(list)?.list().len()).expect("small")),
            E::First(list) => V::Opt(self.value(list)?.list().first().copied()),
            E::Values(map) => {
                let V::Map(map) = self.value(map)? else { panic!("a map") };
                V::List(map.into_values().collect())
            }
            E::Pairs(key, value) => V::Map(BTreeMap::from([(self.value(key)?.int(), self.value(value)?.int())])),
            E::With(map, key, value) => {
                let V::Map(mut map) = self.value(map)? else { panic!("a map") };
                let (key, value) = (self.value(key)?.int(), self.value(value)?.int());
                map.insert(key, value);
                V::Map(map)
            }
            E::Without(map, key) => {
                let V::Map(mut map) = self.value(map)? else { panic!("a map") };
                map.remove(&self.value(key)?.int());
                V::Map(map)
            }
            E::At(map, key) => {
                let V::Map(map) = self.value(map)? else { panic!("a map") };
                V::Opt(map.get(&self.value(key)?.int()).copied())
            }
            E::Map(list, item, body) => {
                let mut out = Vec::new();
                for n in self.value(list)?.list() {
                    out.push(self.over(vec![(item.as_str(), V::Int(n))], body)?.int());
                }
                V::List(out)
            }
            E::Sum(list, item, body) => {
                let mut sum = 0;
                for n in self.value(list)?.list() {
                    sum += self.over(vec![(item.as_str(), V::Int(n))], body)?.int();
                }
                small(sum)
            }
            E::Fold(list, from, sum, item, body) => {
                let list = self.value(list)?.list();
                let mut held = self.value(from)?;
                for n in list {
                    held = self.over(vec![(sum.as_str(), held), (item.as_str(), V::Int(n))], body)?;
                }
                held
            }
            E::Filter(list, keep) => {
                let list = self.value(list)?.list();
                let keep = self.value(keep)?;
                let mut out = Vec::new();
                for n in list {
                    if self.apply(&keep, n)?.holds() {
                        out.push(n);
                    }
                }
                V::List(out)
            }
            E::MapValues(map, item, body) => {
                let V::Map(map) = self.value(map)? else { panic!("a map") };
                let each = |(key, n)| Ok((key, self.over(vec![(item.as_str(), V::Int(n))], body)?.int()));
                V::Map(map.into_iter().map(each).collect::<Result<_, Leave<'p>>>()?)
            }
            E::Each(list, method, given, by) => {
                let list = self.value(list)?.list();
                let given = given.iter().map(|e| self.value(e)).collect::<Result<Vec<V<'p>>, Leave<'p>>>()?;
                self.left = self.left.checked_sub(list.len()).ok_or(Leave::Long)?;
                self.asked(method, list, &given, by.as_ref())?
            }
            E::Function(param, body) => V::Func(Rc::new((param.as_str(), body, self.names.clone()))),
            E::Apply(name, arg) => {
                let function = self.names.iter().rev().find(|(held, _)| *held == name).expect("a function").1.clone();
                let arg = self.value(arg)?.int();
                self.apply(&function, arg)?
            }
            E::Call(at, args) => {
                let pure = &self.pures[*at];
                let args = args.iter().map(|arg| self.value(arg)).collect::<Result<Vec<V<'p>>, Leave<'p>>>()?;
                let names = pure.params.iter().map(|(name, _)| name.as_str()).zip(args).collect();
                self.called(names, &pure.body)?
            }
            E::Try(e) => match self.value(e)? {
                V::Opt(Some(n)) => V::Int(n),
                V::Opt(None) => return Err(Leave::Return(V::Opt(None))),
                _ => panic!("an option"),
            },
        })
    }
}

fn program(text: &str) -> Program {
    parse(text, None).and_then(compile).unwrap_or_else(|why| {
        let all: Vec<String> = std::iter::once(&why).chain(&why.all).map(ToString::to_string).collect();
        panic!("{}\n{text}", all.join("\n"))
    })
}

fn run(code: &Code, name: &str, args: &[Value]) -> Result<Value, Stop> {
    let func = code.pure(name).expect("a pure");
    Machine::new().run(code, func, args.iter().cloned(), &mut NoHooks, &NoNames)
}

fn drawn(seed: u64) -> Vec<Pure> {
    let mut it = Drawing {
        seed,
        names: Vec::new(),
        own: 0,
        looping: false,
        gives: Kind::Int,
        tries: false,
        pures: Vec::new(),
        again: false,
        left: 0,
        counters: 0,
    };
    let given = [("n", Kind::Int), ("m", Kind::List), ("k", Kind::Map), ("s", Kind::Held)];
    vec![
        it.pure(&[("m", Kind::List)], Kind::Opt, false, 14),
        it.pure(&[("n", Kind::Int), ("m", Kind::List)], Kind::List, true, 18),
        it.pure(&[("h", Kind::Func), ("n", Kind::Int)], Kind::Int, false, 14),
        it.pure(&given, Kind::Int, false, 40),
        it.pure(&given, Kind::Map, false, 40),
        it.pure(&given, Kind::Opt, false, 40),
        it.pure(&given, Kind::Held, false, 40),
    ]
}

// The values the pures drawn last are given.
fn given() -> [[V<'static>; 4]; 3] {
    let of = |n: i64, list: &[i64], map: &[(i64, i64)], held: V<'static>| {
        [V::Int(n), V::List(list.to_vec()), V::Map(map.iter().copied().collect()), held]
    };
    [
        of(3, &[4, -1, 7], &[(1, 5), (4, 0)], V::Held(2, vec![V::Int(5), V::List(vec![3, 8])])),
        of(0, &[], &[], V::Held(0, Vec::new())),
        of(6, &[2, 2, 9, 0, 1], &[(2, 2), (0, 9), (9, 1)], V::Held(1, vec![V::Int(4)])),
    ]
}

// Holds the program of a seed to its reading, and says how many of its pures were read to their end.
fn hold(seed: u64) -> usize {
    let pures = drawn(seed);
    let text = written(&pures, None);
    let prog = program(&text);
    // As it is shown, before the checker names anything of it.
    let items = parse(&text, None).expect("it parses");
    let bodies: Vec<String> = items
        .iter()
        .filter_map(|item| if let ItemKind::Pure(pure) = &item.kind { Some(show_written(&pure.body)) } else { None })
        .collect();
    let shown = written(&pures, Some(&bodies));
    // As a window is sent it.
    let sent: Vec<_> = prog
        .pures
        .keys()
        .map(|name| {
            let pure = prog.pure(name).expect("a pure");
            let params: Vec<&str> = pure.params.iter().map(|param| param.name.as_str()).collect();
            (name, params, expr_of(&body_value(&pure.body)))
        })
        .collect();
    let window =
        Code::of_pures(sent.iter().map(|(name, params, body)| (*name, params.clone(), body)), &Kinds::default());
    let ways =
        [("written", &text, Code::new(&prog)), ("shown", &shown, Code::new(&program(&shown))), ("sent", &text, window)];
    let mut read = 0;
    for args in given() {
        let values: Vec<Value> = args.iter().map(V::value).collect();
        for (at, pure) in pures.iter().enumerate().skip(3) {
            let mut reading = Reading { pures: &pures, names: Vec::new(), left: 200_000, deep: 0 };
            let names = pure.params.iter().map(|(name, _)| name.as_str()).zip(args.iter().cloned()).collect();
            let Ok(want) = reading.called(names, &pure.body) else { continue };
            read += 1;
            let want = Ok(want.value());
            for (way, text, code) in &ways {
                let gave = run(code, &format!("p{at}"), &values);
                assert_eq!(gave, want, "p{at} of {values:?}, as it is {way}, of the seed {seed}\n{text}");
            }
        }
    }
    read
}

#[test]
fn a_program_drawn_at_random_gives_what_a_reading_that_copies_every_value_gives() {
    let programs = std::env::var("SKELPY_DRAWN").ok().and_then(|n| n.parse().ok()).unwrap_or(100);
    // A thread of a server has as much, and more than one of a test.
    let all = move || (1..=programs).map(|n: u64| hold(n * 0x9E37_79B9 + 7)).sum();
    let read: usize = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(all)
        .expect("a thread")
        .join()
        .expect("they give the same");
    assert!(read > usize::try_from(programs).expect("small") * 8, "only {read} were read to their end");
}
