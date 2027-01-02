//! The engine: the evaluator as what a compiled screen asks for the value of an expression its own code does not
//! compute (docs/design/compiled.md, "The engine as a reserve"). It is the machine of the core with the bytes of a
//! value, and nothing of a window: no painter, no session, no protocol. A page loads it as a module of WebAssembly
//! (`abi`), only when a screen needs it, and what is built for a machine reads the same thing as a library.
//!
//! A screen gives the engine, once, the expressions it asks of it and the pures they reach (`data`), and then asks
//! one by its place: with the values of the names bound around it, the row of a list or what a condition found, the
//! names its window holds, which the engine is told as they change, and what only the page knows, the calls on their
//! way (`Page`). What it answers is what the window of a browser drew of the same expression before a screen was
//! compiled (`skelpy_client::holes`): an expression that stops shows an empty text, and a condition that stops does
//! not hold. But of a value that stopped nothing is given, where that window gave an empty text: a call is not made
//! with what its arguments are not.

#[cfg(target_arch = "wasm32")]
mod abi;
pub mod data;

use data::As;
use skelpy_core::eval::code::{Code, Kinds};
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, Names, NoNames};
use skelpy_core::value::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// What only the page knows, which an expression may ask: the calls of effects its window made, whether it lost its
/// server, whether a person was forgotten.
pub trait Page {
    /// Whether a call of an effect that was given these first is on its way.
    fn pending(&self, name: &str, first: &[Value]) -> bool;
    /// Why the last call of an effect that was given these first was refused: an `Option` of it.
    fn refusal(&self, name: &str, first: &[Value]) -> Value;
    /// Whether the window lost its server.
    fn offline(&self) -> bool;
    /// Whether a person was forgotten.
    fn forgotten(&self, who: &Value) -> bool;
}

/// What the engine answers of an expression.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    /// What was asked of the expression (`As`): its value, the text a page shows of it, what an attribute given it
    /// holds, none when it is not there, whether it holds, or its rows. None at all when its value was asked and it
    /// stopped: what would have been given that value is given nothing.
    pub value: Option<Value>,
    /// What a condition that holds bound, in the order of `Engine::binds`.
    pub binds: Vec<Value>,
    /// Why the expression stopped, as a window says it, when it did.
    pub stopped: Option<String>,
    /// The steps it took.
    pub spent: u64,
}

// What a screen gave: the code of its pures and of its expressions, each by its function and what is asked of it.
struct Load {
    code: Code,
    asked: Vec<(usize, As)>,
    // The version of each record that is not at its first.
    versions: HashMap<String, i64>,
}

/// The evaluator of the expressions of the screens of one page.
#[derive(Default)]
pub struct Engine {
    loads: Vec<Load>,
    // The names each window holds, by the number the page gives the window.
    windows: HashMap<u32, HashMap<String, Value>>,
    machine: Machine,
}

// What an evaluation is given besides names: the steps it may take, and what the page knows.
struct Given<'p> {
    left: u64,
    versions: &'p HashMap<String, i64>,
    page: &'p dyn Page,
}

impl Hooks for Given<'_> {
    fn steps(&self) -> u64 {
        self.left
    }

    fn spent(&mut self, taken: u64) {
        self.left = self.left.saturating_sub(taken);
    }

    fn version(&self, record: &str) -> i64 {
        self.versions.get(record).copied().unwrap_or(1)
    }

    fn pending(&self, name: &str, first: &[Value]) -> bool {
        self.page.pending(name, first)
    }

    fn refusal(&self, name: &str, first: &[Value]) -> Value {
        self.page.refusal(name, first)
    }

    fn offline(&self) -> bool {
        self.page.offline()
    }

    fn forgotten(&self, who: &Value) -> bool {
        self.page.forgotten(who)
    }
}

impl Engine {
    /// An engine that was given nothing.
    #[must_use]
    pub fn new() -> Engine {
        Engine::default()
    }

    /// What a screen asks of the engine, given once (`data::write`): the number its expressions are asked by.
    pub fn load(&mut self, given: &Value) -> usize {
        let data::Given { pures, exprs, kinds } = data::read(given);
        let mut code = Code::of_pures(
            pures.iter().map(|pure| (pure.name.as_str(), pure.params.iter().map(String::as_str).collect(), &pure.body)),
            &kinds,
        );
        let asked = exprs
            .iter()
            .map(|expr| {
                let params: Vec<&str> = expr.params.iter().map(String::as_str).collect();
                let func = if expr.asked == As::Bound {
                    code.add_bound(&expr.body, &params)
                } else {
                    code.add(&expr.body, &params)
                };
                (func, expr.asked)
            })
            .collect();
        self.loads.push(Load { code, asked, versions: kinds.versions });
        self.loads.len() - 1
    }

    /// The names of its window that what a screen gave reads, its expressions and the pures they reach: those the
    /// engine is to be told before one of them is asked.
    #[must_use]
    pub fn names(&self, load: usize) -> &[Arc<str>] {
        self.loads.get(load).map_or(&[], |load| load.code.globals())
    }

    /// A window holds a name with this value now, or holds it no more.
    pub fn set(&mut self, window: u32, name: &str, value: Option<Value>) {
        let names = self.windows.entry(window).or_default();
        match value {
            Some(value) => {
                names.insert(name.to_string(), value);
            }
            None => {
                names.remove(name);
            }
        }
    }

    /// A window is gone, or shows another screen: the names it held are held no more.
    pub fn clear(&mut self, window: u32) {
        self.windows.remove(&window);
    }

    /// An expression of what a screen gave, asked by its place: with the values of the names bound around it, in the
    /// order it was given them, the names its window holds, at most `left` steps, and what the page knows.
    pub fn ask(
        &mut self,
        window: u32,
        load: usize,
        expr: usize,
        bound: Vec<Value>,
        left: u64,
        page: &dyn Page,
    ) -> Answer {
        let found = self.loads.get(load).and_then(|load| Some((load, *load.asked.get(expr)?)));
        let Some((load, (func, asked))) = found else {
            let stopped = Some("the engine was asked an expression it was not given".to_string());
            return Answer { value: None, binds: Vec::new(), stopped, spent: 0 };
        };
        let names: &dyn Names = match self.windows.get(&window) {
            Some(names) => names,
            None => &NoNames,
        };
        let mut given = Given { left, versions: &load.versions, page };
        let mut binds = Vec::new();
        let ran = if asked == As::Bound {
            self.machine.run_bound(&load.code, func, bound, &mut given, names, &mut binds)
        } else {
            self.machine.run(&load.code, func, bound, &mut given, names)
        };
        let spent = left - given.left;
        match ran {
            Ok(value) => Answer { value: asked_of(asked, Some(value)), binds, stopped: None, spent },
            Err(stop) => {
                let stopped = Some(stop.in_a_screen());
                Answer { value: asked_of(asked, None), binds: Vec::new(), stopped, spent }
            }
        }
    }
}

// What is asked of the value of an expression, or of one that stopped: a window takes that one as an empty text, a
// condition that stopped as one that does not hold, and what stopped has no rows (`skelpy_client::holes`).
fn asked_of(asked: As, value: Option<Value>) -> Option<Value> {
    let Some(value) = value else {
        return match asked {
            As::Value => None,
            As::Bound => Some(Value::Bool(false)),
            As::Rows => Some(Value::List(Vec::new().into())),
            As::Shown | As::Given { .. } => Some(Value::text("")),
        };
    };
    Some(match asked {
        As::Value => value,
        As::Shown => shown(&value),
        // What an attribute given a value holds (crates/skelpy-web/src/paint.rs, `attr_value`): an attribute of ARIA
        // says `true` or `false`, and of any other a `Bool` sets it or takes it away, and `none` takes it away.
        As::Given { aria } => match value {
            Value::Bool(on) if aria => Value::text(if on { "true" } else { "false" }),
            Value::Bool(true) => Value::text(""),
            Value::Bool(false) | Value::None => Value::None,
            other => shown(&other),
        },
        As::Bound => Value::Bool(value.is_truthy()),
        As::Rows => match value {
            Value::List(_) => value,
            _ => Value::List(Vec::new().into()),
        },
    })
}

fn shown(value: &Value) -> Value {
    let mut out = String::new();
    value.write_shown(&mut out);
    Value::text(out)
}

/// The names a condition binds when it holds, in the order an answer gives their values.
#[must_use]
pub fn binds(cond: &skelpy_core::syntax::ast::Expr, bound: &[&str]) -> Vec<String> {
    let mut code = Code::of_pures(std::iter::empty(), &Kinds::default());
    let func = code.add_bound(cond, bound);
    code.binds(func).into_iter().map(str::to_string).collect()
}
