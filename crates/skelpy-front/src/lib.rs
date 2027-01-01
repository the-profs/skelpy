//! Skelpy Front: the screens of a program compiled to JavaScript (docs/design/compiled.md, step E6 of the foundation
//! roadmap). A page draws a compiled screen with no engine of the language in it. What it computes, it computes
//! exactly as the evaluator does (`skelpy_core::eval`), or it does not compute it: an expression that JavaScript would
//! not give the same value for is not compiled, and is said with its reason, for the evaluator to work out.
//!
//! This is its first part, the expressions: the pures of a program as functions of JavaScript (`pures`), and what
//! they compute with (`KINDS`, `VALUES`, `CODEC`), which a page fetches once.

mod expr;
mod js;

use skelpy_core::check::program::Program;
use std::fmt::Write;

/// The values of Skelpy as JavaScript holds them (`js/kinds.js`).
pub const KINDS: &str = include_str!("../js/kinds.js");
/// The operations compiled code computes with, each the evaluator's by construction (`js/values.js`).
pub const VALUES: &str = include_str!("../js/values.js");
/// The bytes of a value, read and written in JavaScript (`js/codec.js`).
pub const CODEC: &str = include_str!("../js/codec.js");

/// A pure compiled to a function of JavaScript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compiled {
    /// Its name in the program.
    pub name: String,
    /// The function of the module that is it. It is given what holds the names of the program, then its arguments.
    pub function: String,
}

/// The pures of a program as a module of JavaScript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pures {
    /// The module: the functions, and `pures`, each compiled pure by its name.
    pub module: String,
    /// The pures that are compiled, in the order of the program.
    pub compiled: Vec<Compiled>,
    /// The pures that are the evaluator's, each with the reason, in the order of the program.
    pub engine: Vec<(String, String)>,
}

/// The pures of a program compiled to one module of JavaScript, which imports what it computes with from the folder
/// `runtime`, `./runtime` or an address. A pure whose body holds what is not compiled is left to the evaluator, with
/// the reason.
#[must_use]
pub fn pures(prog: &Program, runtime: &str) -> Pures {
    let mut writer = expr::Compiler::new(prog);
    let (mut compiled, mut engine) = (Vec::new(), Vec::new());
    for name in prog.pures.keys() {
        match writer.pure(name) {
            Ok(function) => compiled.push(Compiled { name: name.to_string(), function }),
            Err(why) => engine.push((name.to_string(), why.0)),
        }
    }
    let mut module = writer.module(runtime);
    module.push_str("export const pures = {\n");
    for pure in &compiled {
        let _ = writeln!(module, "  {}: {},", js::text(&pure.name), pure.function);
    }
    module.push_str("}\n");
    Pures { module, compiled, engine }
}
