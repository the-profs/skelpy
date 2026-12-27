//! The expressions of a screen, evaluated in the window as the compiler evaluates them: each compiled once, the first
//! time it is drawn, to the code of the core's machine, with the pures the window previews, and run with the window's
//! names, the names it is drawn inside, and what only the window knows.

use crate::calls::Calls;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Global, Hooks, Names, Stop};
use skelpy_core::map::Map;
use skelpy_core::value::Value;
use skelpy_core::wire::expr_of;
use std::collections::HashSet;
use std::sync::Arc;

/// A name the nodes inside see: a row of a `for`, what `is some(name)` found, or an own value, with the place of the
/// instance it belongs to, whose value is the instance's as it is now.
#[derive(Clone, Debug)]
pub struct Binding {
    /// The name.
    pub name: Arc<str>,
    /// Its value where it was bound.
    pub value: Value,
    /// The place of the instance whose own value it is, or nothing.
    pub own: Option<Arc<str>>,
}

/// What only the window knows: the calls of effects it made, whether its caller was forgotten, whether it lost the
/// server.
pub struct Known<'w> {
    /// The calls of effects.
    pub calls: &'w Calls,
    /// Whether the window's caller was forgotten.
    pub caller_forgotten: bool,
    /// Who the caller is, as the window was sent.
    pub caller: Option<&'w Value>,
    /// Whether the window lost the server.
    pub offline: bool,
    /// The steps left of those a paint takes at most (`bounds::READ_STEPS`), so none holds the page for long.
    pub left: &'w mut u64,
}

impl Hooks for Known<'_> {
    fn steps(&self) -> u64 {
        *self.left
    }

    fn spent(&mut self, taken: u64) {
        *self.left = self.left.saturating_sub(taken);
    }

    fn pending(&self, name: &str, first: &[Value]) -> bool {
        self.calls.pending(name, first)
    }

    fn refusal(&self, name: &str, first: &[Value]) -> Value {
        self.calls.refusal(name, first)
    }

    fn offline(&self) -> bool {
        self.offline
    }

    fn forgotten(&self, who: &Value) -> bool {
        self.caller_forgotten && self.caller.is_some_and(|caller| caller == who)
    }
}

/// The names an expression reads: those it is drawn inside, the innermost first, then the window's.
pub struct Scope<'w> {
    /// The window's names.
    pub env: &'w Map<String, Value>,
    /// Those an expression is drawn inside, the outermost first.
    pub bound: &'w [Binding],
    /// The own values of the instances drawn, by their places.
    pub owns: &'w Map<Arc<str>, Value>,
}

impl Names for Scope<'_> {
    fn value(&self, name: Global<'_>) -> Option<&Value> {
        for binding in self.bound.iter().rev() {
            if *binding.name == *name.name {
                return Some(binding.own.as_ref().and_then(|own| self.owns.get(own)).unwrap_or(&binding.value));
            }
        }
        self.env.get(name.name)
    }
}

/// The code of a screen's expressions, each compiled the first time it is evaluated, by the place of what the server
/// sent of it, which is the same until the next snapshot.
pub struct Holes {
    code: Code,
    compiled: Map<usize, (usize, Vec<String>)>,
    machine: Machine,
    binds: Vec<Value>,
}

impl Default for Holes {
    fn default() -> Holes {
        Holes::new(&Value::None)
    }
}

// Where a value sent is held, which names it until what holds it is let go.
fn place_of(expr: &Value) -> Option<usize> {
    match expr {
        Value::Rec(rec) => Some(rec.addr()),
        _ => None,
    }
}

impl Holes {
    /// The code of the pures a snapshot sends: each `{ name, params, body }`.
    #[must_use]
    pub fn new(pures: &Value) -> Holes {
        let mut sent: Vec<(String, Vec<String>, skelpy_core::syntax::ast::Expr)> = Vec::new();
        for item in pures.items().iter() {
            let (Some(Value::Text(name)), Some(body)) = (item.field("name"), item.field("body")) else { continue };
            if name.is_empty() {
                continue;
            }
            let params = item
                .field("params")
                .map(|params| {
                    params
                        .items()
                        .iter()
                        .filter_map(|p| if let Value::Text(p) = p { Some(p.to_string()) } else { None })
                })
                .into_iter()
                .flatten()
                .collect();
            sent.push((name.to_string(), params, expr_of(body)));
        }
        let code = Code::of_pures(
            sent.iter().map(|(name, params, body)| (name.as_str(), params.iter().map(String::as_str).collect(), body)),
            HashSet::new(),
        );
        Holes { code, compiled: Map::default(), machine: Machine::new(), binds: Vec::new() }
    }

    fn func(&mut self, expr: &Value, bound: bool) -> usize {
        let key = place_of(expr).map(|at| at * 2 + usize::from(bound));
        if let Some((func, _)) = key.and_then(|key| self.compiled.get(&key)) {
            return *func;
        }
        let decoded = expr_of(expr);
        let func = if bound { self.code.add_bound(&decoded, &[]) } else { self.code.add(&decoded, &[]) };
        let names = self.code.binds(func).into_iter().map(str::to_string).collect();
        if let Some(key) = key {
            self.compiled.insert(key, (func, names));
        }
        func
    }

    /// An expression's value; a mistake as it runs is said, and gives an empty text.
    pub fn value(&mut self, expr: &Value, scope: &Scope<'_>, known: &mut Known<'_>, said: &mut Vec<String>) -> Value {
        let func = self.func(expr, false);
        match self.machine.run(&self.code, func, std::iter::empty(), known, scope) {
            Ok(value) => value,
            Err(stop) => {
                said.push(stopped(&stop));
                Value::text("")
            }
        }
    }

    /// A condition's value, and the names it binds when it holds.
    pub fn bound(
        &mut self,
        expr: &Value,
        scope: &Scope<'_>,
        known: &mut Known<'_>,
        said: &mut Vec<String>,
    ) -> (Value, Vec<(String, Value)>) {
        let func = self.func(expr, true);
        let key = place_of(expr).map(|at| at * 2 + 1);
        let names: Vec<String> = key.and_then(|key| self.compiled.get(&key)).map_or_else(
            || self.code.binds(func).into_iter().map(str::to_string).collect(),
            |(_, names)| names.clone(),
        );
        match self.machine.run_bound(&self.code, func, std::iter::empty(), known, scope, &mut self.binds) {
            Ok(value) => (value, names.into_iter().zip(self.binds.drain(..)).collect()),
            Err(stop) => {
                said.push(stopped(&stop));
                (Value::Bool(false), Vec::new())
            }
        }
    }
}

// Why an expression stopped, as the console says it.
fn stopped(stop: &Stop) -> String {
    match stop {
        Stop::Said(why) => why.clone(),
        Stop::Halt { failure, .. } => failure.clone(),
        Stop::Wait => "an expression of a screen waits for another system, which only the server reaches".into(),
        Stop::Gave(_) => "an expression of a screen has nothing a ? or a return ends".into(),
        Stop::Spent(at) => Stop::spent(at),
    }
}
