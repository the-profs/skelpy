//! What a screen gives the engine, once: the expressions it asks of it, each with what is asked of it and the names
//! bound around it, and the pures they reach. It is one value (docs/spec/values.md), so a module of a screen carries
//! it as its bytes: a list of the pures, each its name, its parameters and its body, of the expressions, each what is
//! asked, the names bound and its body, and of the records of the program that are not at their first version, each
//! its name and its version, which a record an expression makes is made at. A body is an expression as a server
//! sends one to a window (`skelpy_core::wire`). The compiler of a screen writes it (`write`) and the engine reads it
//! (`read`), here, so the two never read it apart.

use skelpy_core::eval::code::Kinds;
use skelpy_core::syntax::ast::Expr;
use skelpy_core::value::Value;
use skelpy_core::value::list::List;
use skelpy_core::wire::{body_value, expr_of, expr_value};
use std::collections::HashSet;

/// What a screen asks of an expression.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum As {
    /// Its value.
    Value,
    /// The text a page shows of its value, in a text or in an attribute with holes.
    Shown,
    /// What an attribute given its value holds, or none when the attribute is not there; one of ARIA says `true` or
    /// `false` of a `Bool`, where any other is there or not.
    Given {
        /// Whether the attribute is of ARIA.
        aria: bool,
    },
    /// Whether it holds, as the condition of an `s-if` or of an event, with what it binds when it does.
    Bound,
    /// The rows of its value: the items of a list, and none of anything else.
    Rows,
}

impl As {
    fn number(self) -> i64 {
        match self {
            As::Value => 0,
            As::Shown => 1,
            As::Given { aria: false } => 2,
            As::Given { aria: true } => 3,
            As::Bound => 4,
            As::Rows => 5,
        }
    }

    fn of(number: i64) -> As {
        match number {
            1 => As::Shown,
            2 => As::Given { aria: false },
            3 => As::Given { aria: true },
            4 => As::Bound,
            5 => As::Rows,
            _ => As::Value,
        }
    }
}

/// A pure an expression reaches: its name, its parameters, and its body.
#[derive(Clone, Debug)]
pub struct Pure {
    /// Its name.
    pub name: String,
    /// The names of its parameters.
    pub params: Vec<String>,
    /// Its body.
    pub body: Expr,
}

/// An expression a screen asks of the engine.
#[derive(Clone, Debug)]
pub struct Asked {
    /// What is asked of it.
    pub asked: As,
    /// The names bound around it that it is given the values of, in their order.
    pub params: Vec<String>,
    /// The expression.
    pub body: Expr,
}

fn texts(names: &[String]) -> Value {
    Value::List(names.iter().map(|name| Value::text(name.as_str())).collect())
}

fn list(items: Vec<Value>) -> Value {
    Value::List(items.into())
}

/// What a screen gives the engine.
#[derive(Clone, Debug, Default)]
pub struct Given {
    /// The pures its expressions reach.
    pub pures: Vec<Pure>,
    /// The expressions it asks, each by its place here.
    pub exprs: Vec<Asked>,
    /// What the program says of its kinds, so that the engine's code of them is the program's own.
    pub kinds: Kinds,
}

/// What a screen gives the engine, as one value.
#[must_use]
pub fn write(given: &Given) -> Value {
    let Given { pures, exprs, kinds } = given;
    let pures = pures
        .iter()
        .map(|pure| list(vec![Value::text(pure.name.as_str()), texts(&pure.params), body_value(&pure.body)]))
        .collect();
    let exprs = exprs
        .iter()
        .map(|expr| list(vec![Value::Int(expr.asked.number()), texts(&expr.params), expr_value(&expr.body)]))
        .collect();
    // Each in the order of its names, so that what is written of a program is the same each time.
    let sorted = |names: &HashSet<String>| {
        let mut names: Vec<&String> = names.iter().collect();
        names.sort();
        Value::List(names.into_iter().map(|name| Value::text(name.as_str())).collect())
    };
    let mut versions: Vec<(&String, &i64)> = kinds.versions.iter().collect();
    versions.sort();
    let versions =
        versions.into_iter().map(|(name, version)| list(vec![Value::text(name.as_str()), Value::Int(*version)]));
    let nests = kinds.nests.as_ref().map_or(Value::None, sorted);
    list(vec![list(pures), list(exprs), sorted(&kinds.tags), nests, list(versions.collect())])
}

fn names(value: Option<&Value>) -> Vec<String> {
    let texts = value.map(|names| {
        names.items().iter().filter_map(|name| match name {
            Value::Text(name) => Some(name.to_string()),
            _ => None,
        })
    });
    texts.into_iter().flatten().collect()
}

/// What `write` wrote, read: what is not written so is read as what holds nothing, and asks nothing.
#[must_use]
pub fn read(given: &Value) -> Given {
    let part = |at: usize| given.items().get(at).map(Value::items).into_iter().flat_map(List::iter);
    let pures = part(0)
        .filter_map(|pure| {
            let pure = pure.items();
            let Some(Value::Text(name)) = pure.get(0) else { return None };
            Some(Pure { name: name.to_string(), params: names(pure.get(1)), body: expr_of(pure.get(2)?) })
        })
        .collect();
    let exprs = part(1)
        .filter_map(|expr| {
            let expr = expr.items();
            let Some(Value::Int(asked)) = expr.get(0) else { return None };
            Some(Asked { asked: As::of(*asked), params: names(expr.get(1)), body: expr_of(expr.get(2)?) })
        })
        .collect();
    let versions = part(4)
        .filter_map(|record| match (record.items().get(0), record.items().get(1)) {
            (Some(Value::Text(name)), Some(Value::Int(version))) => Some((name.to_string(), *version)),
            _ => None,
        })
        .collect();
    let nests = match given.items().get(3) {
        Some(nests @ Value::List(_)) => Some(names(Some(nests)).into_iter().collect()),
        _ => None,
    };
    let kinds = Kinds { tags: names(given.items().get(2)).into_iter().collect(), nests, versions };
    Given { pures, exprs, kinds }
}
