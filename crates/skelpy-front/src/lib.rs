//! Skelpy Front: the screens of a program compiled to JavaScript (docs/design/compiled.md, step E6 of the foundation
//! roadmap). A page draws a compiled screen with no engine of the language in it. What it computes, it computes
//! exactly as the evaluator does (`skelpy_core::eval`), or it does not compute it: an expression that JavaScript would
//! not give the same value for is not compiled, and is said with its reason, for the evaluator to work out.
//!
//! Its parts so far: the pures of a program as functions of JavaScript (`pures`); a screen as a module that draws it
//! (`screen`); what a page downloads (`build`), each screen of a program and one module of what they are drawn
//! and compute with, which holds only what they reach (`KINDS`, `VALUES`, `FRONT`); and what a page of a Skelpy
//! server downloads (`served`), the same with the window's session and its socket (`CODEC`, `SESSION`, `CONNECT`),
//! and the sentences Skelpy says of its own (`says`).

mod expr;
mod js;
mod link;
mod screen;

pub use screen::Left;

use expr::From;
use skelpy_core::check::program::Program;
use skelpy_core::sentences::{FAILURES, INVALID, NO_PAGE, sentence};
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
/// A window of compiled screens on a Skelpy server: its socket, the history of the browser, and what a page keeps for
/// the one loaded after it (`js/connect.js`).
pub const CONNECT: &str = include_str!("../js/connect.js");

/// The engine as a page asks it: what gives it the expressions of a screen and asks each (`js/engine.js`).
pub const ENGINE_JS: &str = include_str!("../js/engine.js");
/// The engine, a module of WebAssembly: the evaluator (`skelpy-engine`), which a page fetches only when one of its
/// screens asks it an expression.
pub const ENGINE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/engine.wasm"));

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

/// The screens of a program that hold what is not compiled, in the order of their names: each by its name, with what
/// it holds. They are the window's of today.
pub type LeftScreens = Vec<(String, Vec<Left>)>;

/// The screens of a program as a page downloads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    /// Each compiled screen, in the order of their names: its name and its module.
    pub screens: Vec<(String, String)>,
    /// The screens that hold what is not compiled.
    pub left: LeftScreens,
    /// What the compiled screens are drawn and compute with, one module that holds what they reach and no more. It
    /// gives `open`, which makes the window of a page.
    pub common: String,
}

/// The screens of a program compiled for a page: each a module that imports from `common`, the address of the one
/// module they share, as a module of a screen says it. Both are written without what only a reader needs.
#[must_use]
pub fn build(prog: &Program, common: &str) -> Built {
    let (compiled, left) = screens(prog, common);
    let mut wanted = BTreeSet::from(["open"]);
    wanted.extend(compiled.iter().flat_map(|(_, module)| &module.imports));
    let screens = compiled.into_iter().map(|(name, module)| (name, link::compact(&module.text))).collect();
    Built { screens, left, common: link::link(&[KINDS, VALUES, FRONT], &wanted, link::Gives::Held) }
}

// Each screen of a program compiled to a module that imports from `common`, in the order of their names, and the
// screens that hold what is not compiled.
fn screens(prog: &Program, common: &str) -> (Vec<(String, screen::Module)>, LeftScreens) {
    let (mut compiled, mut left) = (Vec::new(), Vec::new());
    for name in prog.screens.keys() {
        let Some(screen) = prog.screen(name) else { continue };
        match screen::screen(prog, screen, From::Joined(common)) {
            Ok(module) => compiled.push((name.to_string(), module)),
            Err(what) => left.push((name.to_string(), what)),
        }
    }
    (compiled, left)
}

/// The screens of a program as a page of a Skelpy server downloads them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Served {
    /// The module of the page: what the screens are drawn and compute with, and the window with its session and its
    /// socket, which holds what they reach and no more.
    pub common: String,
    /// The address of that module, which each screen imports it by.
    pub address: String,
    /// Each screen, in the order of their names: its name and its module.
    pub screens: Vec<(String, String)>,
}

/// Where the page of a server holds what its window opens on, each as the JavaScript of the page says it. A name
/// that stands alone in the module of the page is the module's own, and is written shorter: what the page holds is
/// said as the browser's own holds it, `window.name`.
#[derive(Clone, Copy, Debug)]
pub struct Opens<'a> {
    /// The element the screen is drawn in.
    pub app: &'a str,
    /// The element the sentences Skelpy says of its own are said in.
    pub says: &'a str,
    /// The socket of the window, which the page opened as it was read.
    pub live: &'a str,
}

/// The screens of a program compiled for a page of a Skelpy server. As its module is read the page opens its window
/// on what `opens` names (`connect`, in `js/connect.js`); `address` gives the address of that module, from the module
/// itself, so a server can name it by what it holds and a browser keeps it for as long as it is that one.
///
/// The module holds what the program reaches and no more. What reads the rows of a flow after what changed of them,
/// and what reads a map or a set, is each in the page of a program of which a window may hold one
/// (`Program::shows_rows`, `Program::shows_a_table`), and in no other.
///
/// # Errors
///
/// When a screen holds what is not compiled, each such screen with what: the page of such a program is the window's
/// of today, whole, until the compiler takes what its screens hold.
pub fn served(prog: &Program, opens: Opens, address: impl FnOnce(&str) -> String) -> Result<Served, LeftScreens> {
    // The address is of what the module holds, which is what the screens import of it: they are compiled before it
    // is known, and their first line, which says it, is written again after.
    const HELD: &str = "front";
    let (compiled, left) = screens(prog, HELD);
    if !left.is_empty() {
        return Err(left);
    }
    let wanted: BTreeSet<&str> = compiled.iter().flat_map(|(_, module)| module.imports.iter().copied()).collect();
    let reads = match (prog.shows_rows(), prog.shows_a_table()) {
        (false, false) => "",
        (true, false) => ", rowsAfter",
        (false, true) => ", 0, entriesAfter",
        (true, true) => ", rowsAfter, entriesAfter",
    };
    let starts = format!("connect({}, {}, {}{reads})\n", opens.app, opens.says, opens.live);
    // The page runs the module and its screens import from it: it gives what they take, and nothing to anyone else.
    let common = link::link(&[KINDS, VALUES, CODEC, FRONT, SESSION, CONNECT, &starts], &wanted, link::Gives::Wanted);
    let address = address(&common);
    let (held, said) = (js::text(HELD), js::text(&address));
    let screens = compiled
        .into_iter()
        .map(|(name, module)| {
            let text = match module.text.split_once('\n') {
                Some((import, rest)) if import.starts_with("import ") && import.ends_with(&held) => {
                    format!("{}{said}\n{rest}", &import[..import.len() - held.len()])
                }
                _ => module.text,
            };
            (name, link::compact(&text))
        })
        .collect();
    Ok(Served { common, address, screens })
}

/// The sentences Skelpy says of its own to a person at a window, in the language of a tag, as JSON: each sentence by
/// its word (`skelpy_core::sentences`). It is no module: a page asks for it again when it did not come, which a
/// browser does not do of a module in every version of it.
#[must_use]
pub fn says(language: &str) -> String {
    let words = FAILURES.iter().chain([NO_PAGE, INVALID].iter());
    let said: Vec<String> =
        words.map(|word| format!("{}:{}", js::text(word), js::text(sentence(word, language)))).collect();
    format!("{{{}}}\n", said.join(","))
}
