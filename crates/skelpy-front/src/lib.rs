//! Skelpy Front: the screens of a program compiled to JavaScript (docs/design/compiled.md, step E6 of the foundation
//! roadmap). A page draws a compiled screen with no engine of the language in it. What it computes, it computes
//! exactly as the evaluator does (`skelpy_core::eval`), or it does not compute it: an expression that JavaScript would
//! not give the same value for is not compiled, and is said with its reason, for the evaluator to work out.
//!
//! Its parts so far: the pures of a program as functions of JavaScript (`pures`); a screen as a module that draws it
//! (`screen`); and what a page downloads (`build`), each screen of a program and one module of what they are drawn
//! and compute with, which holds only what they reach (`KINDS`, `VALUES`, `FRONT`).

mod expr;
mod js;
mod link;
mod screen;

pub use screen::Left;

use expr::From;
use skelpy_core::check::program::Program;
use std::collections::BTreeSet;
use std::fmt::Write;

/// The values of Skelpy as JavaScript holds them (`js/kinds.js`).
pub const KINDS: &str = include_str!("../js/kinds.js");
/// The operations compiled code computes with, each the evaluator's by construction (`js/values.js`).
pub const VALUES: &str = include_str!("../js/values.js");
/// The bytes of a value, read and written in JavaScript (`js/codec.js`).
pub const CODEC: &str = include_str!("../js/codec.js");
/// What a compiled screen is drawn with, and the window that holds it (`js/front.js`).
pub const FRONT: &str = include_str!("../js/front.js");
/// A window's session with a Skelpy server, the protocol of a window in JavaScript (`js/session.js`).
pub const SESSION: &str = include_str!("../js/session.js");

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
    let mut module = writer.module(From::Sources(runtime));
    module.push_str("export const pures = {\n");
    for pure in &compiled {
        let _ = writeln!(module, "  {}: {},", js::text(&pure.name), pure.function);
    }
    module.push_str("}\n");
    Pures { module, compiled, engine }
}

/// A screen of a program compiled to a module of JavaScript, which imports what it is drawn with from the folder
/// `runtime`, the sources as they are written. What of the screen is not compiled is said, each with the line of the
/// view and the reason: such a screen is the window's of today until the compiler takes what it holds.
///
/// # Errors
///
/// When the program has no screen of this name, or the screen holds what is not compiled.
pub fn screen(prog: &Program, name: &str, runtime: &str) -> Result<String, Vec<Left>> {
    let Some(screen) = prog.screen(name) else {
        return Err(vec![Left { line: 0, what: format!("the screen {name}, which the program has not") }]);
    };
    screen::screen(prog, screen, From::Sources(runtime)).map(|module| module.text)
}

/// The screens of a program as a page downloads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    /// Each compiled screen, in the order of their names: its name and its module.
    pub screens: Vec<(String, String)>,
    /// The screens that hold what is not compiled, each with what: the window's of today.
    pub left: Vec<(String, Vec<Left>)>,
    /// What the compiled screens are drawn and compute with, one module that holds what they reach and no more. It
    /// gives `open`, which makes the window of a page.
    pub common: String,
}

/// The screens of a program compiled for a page: each a module that imports from `common`, the address of the one
/// module they share, as a module of a screen says it. Both are written without what only a reader needs.
#[must_use]
pub fn build(prog: &Program, common: &str) -> Built {
    let (mut screens, mut left) = (Vec::new(), Vec::new());
    let mut wanted = BTreeSet::from(["open"]);
    for name in prog.screens.keys() {
        let Some(screen) = prog.screen(name) else { continue };
        match screen::screen(prog, screen, From::Joined(common)) {
            Ok(module) => {
                wanted.extend(module.imports);
                screens.push((name.to_string(), link::compact(&module.text)));
            }
            Err(what) => left.push((name.to_string(), what)),
        }
    }
    Built { screens, left, common: link::link(&[KINDS, VALUES, FRONT], &wanted) }
}
