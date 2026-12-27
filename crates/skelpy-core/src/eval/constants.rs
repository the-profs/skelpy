//! The constants of a program: a pure that takes nothing, and that asks nothing of what is outside it as it runs, gives
//! the same value whenever it is called. So it is worked out once, as the code is made, and a call of it is that value
//! where the code keeps it: a table that a loop reads is made once, and what a call computes, its steps, is the same in
//! every run. Whether a pure is one is found by running it with nothing outside it: one run is every run of what is
//! given nothing, so one that asked for nothing then never does.

use super::build::{Builder, Whole};
use super::code::Code;
use super::machine::Machine;
use super::{Global, Hooks, Names, Read, Site, Stop, Totalled};
use crate::check::walk::walk_expr;
use crate::rounds::called_first;
use crate::signature::Algorithm;
use crate::syntax::ast::{Expr, ExprKind};
use crate::value::Value;
use crate::value::json::Reads;
use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// What a pure that takes nothing came to when it was run with nothing outside it.
#[derive(Clone, Debug, PartialEq)]
pub enum Alone {
    /// The one value it gives: it is a constant.
    Gives(Value),
    /// It stops whenever it is called, and why.
    Stops(String),
    /// It asks for something outside it, the state or what a server gives, takes more steps than a reading has, or
    /// gives a function, which is of the code that made it and of no other: it is worked out where it is called, as a
    /// pure that takes something is.
    Asks,
}

/// What each pure of a program that takes nothing came to, by its name.
pub type Constants = BTreeMap<String, Alone>;

/// What the constants of a code are worked out with.
#[derive(Default)]
pub(super) struct With<'p> {
    /// The version of each record of the program. One the program migrates is above the first, and a step makes it at
    /// the version the step goes to, which only the one who runs the step knows: a pure that makes one is no constant.
    pub(super) versions: Option<&'p HashMap<String, i64>>,
    /// The constants of the program, when a code of it was made before: none is worked out again.
    pub(super) known: Option<Arc<Constants>>,
}

// What a pure is run with to find whether it is a constant: nothing, and whether it asked for any of it.
struct Nothing<'a> {
    asked: &'a Cell<bool>,
    versions: Option<&'a HashMap<String, i64>>,
}

struct Unnamed<'a>(&'a Cell<bool>);

impl Names for Unnamed<'_> {
    fn value(&self, _name: Global<'_>) -> Option<&Value> {
        self.0.set(true);
        None
    }
}

// Each thing a host gives is asked for here, and a new one of `Hooks` is to be: what is not asked for stays a constant.
impl Hooks for Nothing<'_> {
    fn server(&self) -> bool {
        self.asked.set(true);
        false
    }

    fn read(&mut self, _name: Global<'_>) {
        self.asked.set(true);
    }

    fn version(&self, record: &str) -> i64 {
        if self.versions.and_then(|versions| versions.get(record)).is_some_and(|version| *version > 1) {
            self.asked.set(true);
        }
        1
    }

    fn id_new(&mut self) -> Result<Value, Stop> {
        self.asked.set(true);
        Err(Stop::said("Id.new is only available inside an effect"))
    }

    fn on_aggregate(&mut self, _total: &Totalled, _rows: &[Value], _each: &[Value]) {
        self.asked.set(true);
    }

    fn declassify(&mut self, _site: &Site, _rows: usize, _value: Value) -> Result<Value, Stop> {
        self.asked.set(true);
        Err(Stop::said("declassify is only available inside an effect"))
    }

    fn pending(&self, _name: &str, _first: &[Value]) -> bool {
        self.asked.set(true);
        false
    }

    fn refusal(&self, _name: &str, _first: &[Value]) -> Value {
        self.asked.set(true);
        Value::None
    }

    fn offline(&self) -> bool {
        self.asked.set(true);
        false
    }

    fn forgotten(&self, _who: &Value) -> bool {
        self.asked.set(true);
        false
    }

    fn query(&mut self, _db: &Value, _sql: &str, _params: Vec<Value>, _read: &Read) -> Result<Value, Stop> {
        self.asked.set(true);
        Err(Stop::said("query is only available on the server"))
    }

    fn verify(&mut self, _secret: &Value, _text: &str) -> Result<bool, Stop> {
        self.asked.set(true);
        Err(Stop::said("verify is only available on the server"))
    }

    fn signed(&mut self, _by: Algorithm, _key: &Value, _message: &[u8], _signature: &[u8]) -> Result<bool, Stop> {
        self.asked.set(true);
        Err(Stop::said("verify is only available on the server"))
    }

    fn outside(
        &mut self,
        _system: &Value,
        method: &str,
        _args: Vec<Value>,
        _reads: Option<&Reads>,
        _personal: bool,
    ) -> Result<Value, Stop> {
        self.asked.set(true);
        Err(Stop::said(format!("{method} is only available on the server")))
    }

    fn times_asked(&self, _system: &str, _method: &str, _with: &[Option<Value>]) -> Result<i64, Stop> {
        self.asked.set(true);
        Err(Stop::said("history is only available in a test"))
    }

    fn is_message(&self, _name: &str) -> bool {
        self.asked.set(true);
        false
    }

    fn message(&mut self, _name: &str, _args: Vec<Value>, _names: &dyn Names) -> Result<Value, Stop> {
        self.asked.set(true);
        Ok(Value::None)
    }
}

impl Code {
    /// The code of each pure, compiled after those it calls, and each pure that takes nothing worked out once it is, so
    /// that a call of a constant compiled after it is its value. Those that call one another are compiled together, and
    /// call one another as any pure is called.
    pub(super) fn compile_pures(&mut self, pures: &[(&str, Vec<&str>, &Expr)], with: With<'_>) {
        let compile = |code: &mut Code, at: usize| {
            let (name, params, body) = &pures[at];
            let within = code.within(Some(name), &body.span, None);
            code.funcs[at] = Builder::compile(code, params, Vec::new(), body, Whole::Pure, (0, within));
        };
        if let Some(known) = with.known {
            for (name, came) in known.iter() {
                if let (Alone::Gives(value), Some(func)) = (came, self.pure(name)) {
                    self.keep_constant(func, value.clone());
                }
            }
            for at in 0..pures.len() {
                compile(self, at);
            }
            self.alone = known;
            return;
        }
        let calls: Vec<Vec<usize>> = pures.iter().map(|(_, _, body)| self.called_by(body)).collect();
        let mut alone = Constants::new();
        let mut machine = Machine::new();
        for round in called_first(pures.len(), |at| calls[at].clone()) {
            for at in &round {
                compile(self, *at);
            }
            for at in round {
                let (name, params, _) = &pures[at];
                if params.is_empty() {
                    let came = self.run_alone(&mut machine, at, with.versions);
                    if let Alone::Gives(value) = &came {
                        self.keep_constant(at, value.clone());
                    }
                    alone.insert((*name).to_string(), came);
                }
            }
        }
        self.alone = Arc::new(alone);
    }

    // The pures an expression names: those it calls, and those it gives as functions.
    fn called_by(&self, body: &Expr) -> Vec<usize> {
        let mut called = Vec::new();
        walk_expr(body, &mut |e| {
            if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } | ExprKind::Name(name) = &e.kind
                && let Some(func) = self.pure(name)
                && !called.contains(&func)
            {
                called.push(func);
            }
        });
        called
    }

    // What a pure that takes nothing comes to, run with nothing outside it.
    fn run_alone(&self, machine: &mut Machine, func: usize, versions: Option<&HashMap<String, i64>>) -> Alone {
        let asked = Cell::new(false);
        let ran = machine.run(self, func, Vec::new(), &mut Nothing { asked: &asked, versions }, &Unnamed(&asked));
        match ran {
            _ if asked.get() => Alone::Asks,
            // A function is its place among those of this code, and the next code of the program keeps its own.
            Ok(value) if value.any(&|part| matches!(part, Value::Func(_))) => Alone::Asks,
            Ok(value) => Alone::Gives(value),
            Err(Stop::Said(why)) => Alone::Stops(why),
            Err(_) => Alone::Asks,
        }
    }
}
